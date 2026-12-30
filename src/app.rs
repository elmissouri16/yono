//! Yono's state, and everything that changes it.

use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use rune::{
    AppHandle, AudioInputDevice, LoginItemStatus, MicPermission, OverlayHandle, Recorder, Shortcut, ShortcutError, ShortcutId,
    ShortcutPhase, TextEdit, Tx, Waker,
};
use rune::privacy::Permission;
use rune_kit::ShortcutRecorderState;

use crate::engine::{Engine, Heard, MOST_WORDS, Progress, Request};
use crate::dictionary;
use crate::macos::{self, Inserted, Last, Paster, Piece};
use crate::mic::Take;
use crate::large;
use crate::packs::{self, Download, Pack};
use crate::pill::{Mode, Pill};
use crate::screen::{self, Seen};
use crate::session::{Effect, Input, Said, Session, Status};
use crate::store::{self, AUTOMATIC, AppRule, Entry, Settings, Store, Typing};
use crate::text::{self, Edit, Replacement, Style, Typed};

/// How often to look for a permission granted in System Settings.
const PERMISSION_CHECK: f64 = 1.0;
/// How often to look whether the microphone is still there.
const MICROPHONE_CHECK: Duration = Duration::from_millis(500);
/// How often "5 min ago" moves on.
const AGE_CHECK: f64 = 30.0;
/// Bytes of earlier dictations that "scratch that" can go back.
const WRITTEN: usize = 4000;
/// How long a Copy button says it copied.
pub const COPIED: f64 = 1.6;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    History,
    Languages,
    Words,
    Replacements,
    Apps,
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Permissions {
    pub microphone: MicPermission,
    pub paste: bool,
}

impl Permissions {
    fn read() -> Self {
        if rune::is_headless() {
            return Self { microphone: MicPermission::Granted, paste: true };
        }
        Self { microphone: Recorder::permission(), paste: macos::can_paste() }
    }
    pub fn complete(self) -> bool {
        self.microphone == MicPermission::Granted && self.paste
    }
}

/// What exists only in a running app: tests of the views go without.
pub struct Services {
    pub handle: AppHandle<Yono>,
    pub pill: OverlayHandle<Pill>,
    pub engine: Engine,
    pub paster: Paster,
    /// None in a headless run without a data folder, which must not touch the user's own.
    pub store: Option<Store>,
    /// Brings the menu bar in line.
    pub on_status: OnStatus,
}

type OnStatus = Box<dyn Fn(Status, &Settings)>;

/// A take from its start until its text is in.
struct Dictation {
    take: u64,
    /// Set once the recording is over.
    job: Option<u64>,
    typing: Typing,
    style: Style,
    typed: Typed,
}

/// What stands for the large model where the others have their language.
pub const ACCURATE: &str = "accurate";

/// A language on its way, or the large model.
pub struct Fetching {
    pub code: &'static str,
    pub pack: &'static Pack,
    /// 0 to 1.
    pub part: f32,
    id: u64,
    _download: Download,
}

impl Fetching {
    /// For `--scene`.
    pub fn sample(code: &'static str, part: f32) -> Self {
        let pack = if code == ACCURATE { &large::PACK } else { packs::of(code).expect("a known language") };
        Self { code, pack, part, id: 0, _download: Download::sample() }
    }
}

pub struct Yono {
    pub settings: Settings,
    pub history: Vec<Entry>,
    pub permissions: Permissions,
    pub page: Page,
    pub search: TextEdit,
    pub language_search: TextEdit,
    pub fetching: Vec<Fetching>,
    /// The language that couldn't be downloaded, and why. Or why the large model couldn't, or doesn't work.
    pub fetch_failed: Option<(&'static str, String)>,
    pub new_word: TextEdit,
    pub new_from: TextEdit,
    pub new_to: TextEdit,
    pub recorder: ShortcutRecorderState,
    pub shortcut_owner: Option<String>,
    /// Why the saved shortcut doesn't work, when it was refused at launch.
    pub shortcut_refused: Option<String>,
    pub devices: Vec<AudioInputDevice>,
    pub login: LoginItemStatus,
    /// The menu in the window that is open, by key.
    pub menu: Option<String>,
    /// The apps that are open, by bundle identifier and name.
    pub open_apps: Vec<(String, String)>,
    /// The entry whose Copy button was just pressed, and when.
    pub copied: Option<(u64, f64)>,
    /// Unix seconds, for ages in History.
    pub now: u64,
    pub services: Option<Services>,
    session: Session,
    take: Option<Take>,
    /// Counts takes, so a microphone that opens late can't speak for a newer one.
    takes: u64,
    dictations: Vec<Dictation>,
    /// The end of what was dictated since launch, for "scratch that".
    written: String,
    fetches: u64,
    listening: bool,
    shortcut_id: Option<ShortcutId>,
    escape_id: Option<ShortcutId>,
    next_permission_check: f64,
    next_age_check: f64,
}

/// The app that a dictation goes to.
fn front_app() -> Option<String> {
    // `YONO_FAKE_APP`: its bundle identifier, for check.sh.
    if rune::is_headless() { std::env::var("YONO_FAKE_APP").ok() } else { macos::front_app() }
}

/// Says so when a text couldn't go where it should.
fn inserted(handle: &AppHandle<Yono>) -> impl FnOnce(Inserted) + Send + 'static {
    let handle = handle.clone();
    move |inserted| {
        let notice = match inserted {
            Inserted::Pasted => return,
            Inserted::Copied => "Copied. Press ⌘V to paste it.",
            Inserted::NotFound => "Yono can't find that sentence here.",
        };
        handle.update(move |s, _| {
            s.permissions = Permissions::read();
            s.show_status(Some(notice.into()));
        });
    }
}

impl Yono {
    pub fn new(settings: Settings, mut history: Vec<Entry>) -> Self {
        let now = store::now();
        store::prune(&mut history, settings.keep_days, now);
        Self {
            recorder: ShortcutRecorderState::new(settings.shortcut.parse().ok()),
            settings,
            history,
            permissions: Permissions::read(),
            page: Page::default(),
            search: TextEdit::new(""),
            language_search: TextEdit::new(""),
            fetching: Vec::new(),
            fetch_failed: None,
            new_word: TextEdit::new(""),
            new_from: TextEdit::new(""),
            new_to: TextEdit::new(""),
            shortcut_owner: None,
            shortcut_refused: None,
            devices: Vec::new(),
            login: LoginItemStatus::Disabled,
            menu: None,
            open_apps: Vec::new(),
            copied: None,
            now,
            services: None,
            session: Session::default(),
            take: None,
            takes: 0,
            dictations: Vec::new(),
            written: String::new(),
            fetches: 0,
            listening: false,
            shortcut_id: None,
            escape_id: None,
            next_permission_check: 0.0,
            next_age_check: 0.0,
        }
    }

    /// The dictation shortcut as keycaps.
    pub fn keycaps(&self) -> Vec<String> {
        self.recorder.keycaps()
    }

    // Dictation

    pub fn feed(&mut self, input: Input, tx: &mut Tx) {
        if input == Input::Cancel {
            self.dictations.clear();
            if let Some(services) = &self.services {
                services.paster.cancel(self.takes);
            }
        }
        let effect = self.session.step(input, tx.clock());
        let mut notice = None;
        match effect {
            Some(Effect::Start) => self.start_take(),
            Some(Effect::Transcribe { job }) => self.finish_take(job),
            Some(Effect::Discard) => {
                self.take = None;
                self.dictations.retain(|d| d.job.is_some());
            }
            Some(Effect::Insert(said)) => self.insert(said),
            Some(Effect::NothingHeard) => notice = Some("Yono didn't hear any words.".to_owned()),
            None => {}
        }
        self.show_status(notice);
    }

    fn start_take(&mut self) {
        let Some(services) = &self.services else { return };
        self.takes += 1;
        self.listening = false;
        let take = self.takes;
        // Without access, all the text waits on the clipboard at the end instead.
        let app = front_app().unwrap_or_default();
        let rule = self.settings.rule(&app).cloned().unwrap_or_default();
        let typing = if self.permissions.paste { rule.typing.unwrap_or(self.settings.typing) } else { Typing::AtEnd };
        self.dictations.push(Dictation { take, job: None, typing, style: rule.style, typed: Typed::new(rule.style) });
        let request = Request { languages: self.settings.spoken(), typing, words: self.settings.words.clone(), screen: self.read_screen() };
        let (progress, reply, opened) = (services.handle.clone(), services.handle.clone(), services.handle.clone());
        let ear = services.engine.listen(
            request,
            move |p| progress.update(move |s, _| s.progress(take, p)),
            move |result| reply.update(move |s, tx| s.heard(take, result, tx)),
        );
        self.take = Some(Take::start(self.settings.microphone.clone(), ear, move |result| {
            opened.update(move |s, tx| s.microphone_opened(take, result, tx));
        }));
    }

    /// Starts reading the window in front, where the text will go.
    fn read_screen(&self) -> Option<Receiver<Seen>> {
        if !self.settings.screen_names {
            return None;
        }
        let (sees, screen) = channel();
        if rune::is_headless() {
            // `YONO_FAKE_SCREEN`: what it says, for check.sh.
            sees.send(vec![(std::env::var("YONO_FAKE_SCREEN").ok()?, 1.0)]).ok()?;
        } else {
            std::thread::spawn(move || sees.send(screen::read_front()));
        }
        Some(screen)
    }

    fn microphone_opened(&mut self, take: u64, opened: Result<(), String>, tx: &mut Tx) {
        if take != self.takes || self.take.is_none() {
            return;
        }
        match opened {
            Ok(()) => {
                self.listening = true;
                self.show_status(None);
                self.sound("Tink");
            }
            Err(message) => {
                self.feed(Input::MicFailed, tx);
                self.show_status(Some(message));
            }
        }
        self.permissions = Permissions::read();
    }

    fn finish_take(&mut self, job: u64) {
        let Some(take) = self.take.take() else { return };
        if let Some(d) = self.dictations.iter_mut().find(|d| d.take == self.takes) {
            d.job = Some(job);
        }
        take.finish();
        self.sound("Pop");
    }

    fn progress(&mut self, take: u64, progress: Progress) {
        // One that was cancelled is no longer here.
        let Some(i) = self.dictations.iter().position(|d| d.take == take) else { return };
        let text = self.tidy(&progress.text, &progress.language, progress.finished);
        let typed = &mut self.dictations[i].typed;
        let edit = if progress.finished { typed.sentence(&text) } else { typed.words(&text) };
        if edit != Edit::default() {
            let piece = self.piece(take, edit, &progress.language, self.dictations[i].style);
            self.type_out(piece);
        }
    }

    fn heard(&mut self, take: u64, result: Result<Heard, String>, tx: &mut Tx) {
        let Some(i) = self.dictations.iter().position(|d| d.take == take) else { return };
        let mut dictation = self.dictations.remove(i);
        let typed = dictation.typing != Typing::AtEnd;
        let (edit, language, problem) = match result {
            Ok(heard) => {
                let cut = heard.cut.then(|| "Yono wrote the first ten minutes.".to_owned());
                let rest = if typed { &heard.rest } else { &heard.text };
                let rest = text::close(&self.tidy(rest, &heard.language, true));
                (dictation.typed.finish(&rest), heard.language, cut)
            }
            Err(message) => (Edit::default(), String::new(), Some(message)),
        };
        let scratched = dictation.typed.scratched;
        let said = Said { take, language, text: dictation.typed.into_text(), style: dictation.style, edit, typed };
        let said = (scratched || said.edit != Edit::default() || !said.text.trim().is_empty()).then_some(said);
        match dictation.job {
            Some(job) => self.feed(Input::Heard { job, said }, tx),
            None => self.feed(Input::MicFailed, tx), // The engine gave up while the key was still down.
        }
        if problem.is_some() {
            self.show_status(problem);
        }
    }

    /// What the user meant to write.
    fn tidy(&self, said: &str, language: &str, finished: bool) -> String {
        let mut text = said.trim().to_owned();
        if self.settings.drop_fillers {
            text = text::drop_repeats(&text::drop_fillers(&text, language), language);
        }
        // "New line" may still go on as "new line of shoes".
        if self.settings.line_breaks && finished {
            text = text::commands(&text);
        }
        // The user's replacements come first, so they win over a spelling of the same length.
        let rules: Vec<_> = self.settings.replacements.iter().cloned().chain(text::spellings(&self.settings.words)).collect();
        text::replace(&text, &rules)
    }

    fn insert(&mut self, said: Said) {
        let mut piece = self.piece(said.take, said.edit, &said.language, said.style);
        let written = said.style.write(&said.text);
        let unstopped = said.style == Style::Open && written != said.text;
        piece.last = Some(Last { text: written.clone(), space: self.settings.trailing_space, unstopped });
        if said.typed { self.type_out(piece) } else { self.paste(piece) }
        // All of it may have been scratched.
        if said.text.trim().is_empty() {
            return;
        }
        text::append(&mut self.written, &said.text);
        let old = self.written.len().saturating_sub(WRITTEN);
        self.written.drain(..self.written.ceil_char_boundary(old));
        self.now = store::now();
        if self.settings.keep_days != Some(0) {
            let id = self.history.iter().map(|e| e.id).max().unwrap_or(0) + 1;
            self.history.insert(0, Entry { id, at: self.now, text: written });
        }
        store::prune(&mut self.history, self.settings.keep_days, self.now);
        self.save_history();
    }

    /// `edit`, with what the paster needs to know about it.
    fn piece(&mut self, take: u64, edit: Edit, language: &str, style: Style) -> Piece {
        let earlier = (0..edit.scratch)
            .map(|_| style.write(self.written.split_off(text::last_sentence(&self.written)).trim()))
            .filter(|s| !s.is_empty())
            .collect();
        let first = edit.text.split_whitespace().next().unwrap_or_default();
        let mine = || self.settings.words.iter().any(|w| w.split(' ').next().is_some_and(|w| first.starts_with(w)));
        let small = edit.first && language.starts_with("en") && dictionary::small(first) && !mine();
        Piece { take, edit, earlier, fit: self.settings.fit, small, last: None }
    }

    fn type_out(&self, piece: Piece) {
        if let Some(services) = self.services.as_ref().filter(|_| !rune::is_headless()) {
            services.paster.type_out(piece, inserted(&services.handle));
        }
    }

    fn sound(&self, name: &'static str) {
        if self.settings.sounds && !rune::is_headless() {
            macos::play(name);
        }
    }

    fn paste(&self, piece: Piece) {
        // Headless: never the real clipboard or keyboard.
        if let Some(services) = self.services.as_ref().filter(|_| !rune::is_headless()) {
            services.paster.insert(piece, inserted(&services.handle));
        }
    }

    pub fn paste_last(&mut self) {
        if let Some(text) = self.history.first().map(|e| e.text.clone()) {
            let mut piece = self.piece(0, Edit { text: text.clone(), first: true, ..Edit::default() }, "", Style::Usual);
            piece.last = Some(Last { text, space: self.settings.trailing_space, unstopped: false });
            self.paste(piece);
        }
    }

    /// The menu bar's "Start Dictation" and "Finish Dictation".
    pub fn toggle_from_menu(&mut self, tx: &mut Tx) {
        if let Some(services) = &self.services {
            services.paster.menu_used();
        }
        self.toggle(tx);
    }

    /// Start or finish where no key is held.
    pub fn toggle(&mut self, tx: &mut Tx) {
        self.feed(Input::Press, tx);
        self.feed(Input::Release, tx);
    }

    /// Brings the pill, the menu bar and the Escape shortcut in line with the session.
    fn show_status(&mut self, notice: Option<String>) {
        let status = self.session.status();
        let mode = match (status, notice) {
            (Status::Recording { hands_free }, _) if self.listening => Mode::Listening { hands_free },
            (Status::Recording { .. }, _) => Mode::Opening,
            (_, Some(message)) => Mode::Notice(message),
            (Status::Transcribing, None) => Mode::Transcribing,
            (Status::Idle, None) => Mode::Hidden,
        };
        let loudness = self.take.as_ref().map(|t| t.loudness.clone()).unwrap_or_default();
        let Some(services) = &self.services else { return };
        services.pill.update(move |p, tx| {
            p.loudness = loudness;
            // Going idle doesn't cut a message short.
            if !(mode == Mode::Hidden && matches!(p.mode, Mode::Notice(_))) {
                p.set(mode, tx);
            }
        });
        (services.on_status)(status, &self.settings);
        // Escape belongs to other apps except while there is something to cancel.
        if status == Status::Idle {
            if let Some(id) = self.escape_id.take() {
                services.handle.unregister_shortcut(id).ok();
            }
        } else if self.escape_id.is_none()
            && let Ok(escape) = "escape".parse()
        {
            let registered = services.handle.register_shortcut(escape, |s: &mut Yono, tx| s.feed(Input::Cancel, tx));
            self.escape_id = registered.inspect_err(|e| eprintln!("yono: Escape can't cancel: {e}")).ok();
        }
    }

    // Settings

    /// Applies a change and saves it.
    pub fn change(&mut self, f: impl FnOnce(&mut Settings)) {
        f(&mut self.settings);
        if let Some(store) = self.store() {
            store.save_settings(&self.settings);
        }
        if let Some(services) = &self.services {
            (services.on_status)(self.session.status(), &self.settings);
        }
    }

    // Languages

    /// Adds a language, downloading its model first when it isn't here yet.
    pub fn add_language(&mut self, code: &'static str) {
        let Some(pack) = packs::of(code) else { return };
        self.fetch(code, pack);
    }

    fn fetch(&mut self, code: &'static str, pack: &'static Pack) {
        self.fetch_failed = None;
        let Some(folder) = self.store().map(Store::models) else { return };
        if folder.has(pack) {
            return self.use_model(code);
        }
        if self.fetching.iter().any(|f| f.code == code) {
            return;
        }
        let Some(services) = &self.services else { return };
        self.fetches += 1;
        let (id, part, done) = (self.fetches, services.handle.clone(), services.handle.clone());
        let download = packs::download(
            &folder,
            pack,
            move |now| {
                part.update(move |s, _| {
                    if let Some(f) = s.fetching.iter_mut().find(|f| f.id == id) {
                        f.part = now;
                    }
                });
            },
            move |result| done.update(move |s, _| s.fetched(id, result)),
        );
        self.fetching.push(Fetching { code, pack, part: 0.0, id, _download: download });
    }

    fn fetched(&mut self, id: u64, result: Result<(), String>) {
        // A stopped one is no longer here.
        let Some(i) = self.fetching.iter().position(|f| f.id == id) else { return };
        let code = self.fetching.remove(i).code;
        match result {
            Ok(()) => self.use_model(code),
            Err(message) => self.fetch_failed = Some((code, message)),
        }
    }

    pub fn stop_fetching(&mut self, code: &str) {
        self.fetching.retain(|f| f.code != code);
    }

    fn use_model(&mut self, code: &'static str) {
        if code == ACCURATE {
            self.change(|s| s.accurate = true);
            self.load_large();
        } else {
            self.use_language(code);
        }
    }

    pub fn fetching_large(&self) -> Option<&Fetching> {
        self.fetching.iter().find(|f| f.code == ACCURATE)
    }

    /// Downloads the large model and uses it, or stops and deletes it.
    pub fn change_accurate(&mut self) {
        if self.settings.accurate {
            self.change(|s| s.accurate = false);
            self.fetch_failed = None;
            self.load_large();
            if let Some(store) = self.store() {
                store.models().remove(&large::PACK);
            }
        } else {
            self.fetch(ACCURATE, &large::PACK);
        }
    }

    /// Tells the engine about the large model, or to let go of it.
    pub fn load_large(&self) {
        let Some(services) = &self.services else { return };
        let Some(store) = &services.store else { return };
        let file = self.settings.accurate.then(|| store.models().path(&large::PACK));
        let handle = services.handle.clone();
        services.engine.use_large(file, move |why| {
            eprintln!("yono: the large model can't be used: {why}");
            handle.update(|s, _| s.fetch_failed = Some((ACCURATE, "It doesn't work on this Mac now. Yono uses the small one.".into())));
        });
    }

    /// With a second language, Yono starts telling them apart by itself.
    fn use_language(&mut self, code: &str) {
        self.language_search = TextEdit::new("");
        self.change(|s| {
            if !s.languages.iter().any(|l| l == code) {
                s.languages.push(code.to_owned());
                s.language = AUTOMATIC.into();
            }
        });
    }

    pub fn choose_language(&mut self, code: &str) {
        self.change(|s| s.language = code.to_owned());
    }

    pub fn remove_language(&mut self, code: &str) {
        self.change(|s| {
            s.languages.retain(|l| l != code);
            if s.language == code {
                s.language = AUTOMATIC.into();
            }
            *s = std::mem::take(s).repair();
        });
        let unused = packs::of(code).filter(|p| !p.languages.iter().any(|(c, _)| self.settings.languages.iter().any(|l| l == c)));
        if let (Some(pack), Some(store)) = (unused, self.store()) {
            store.models().remove(pack);
        }
    }

    // More settings

    pub fn change_keep_days(&mut self, days: Option<u64>) {
        self.change(|s| s.keep_days = days);
        store::prune(&mut self.history, days, store::now());
        self.save_history();
    }

    pub fn change_shortcut(&mut self, next: Option<&Shortcut>) -> Result<(), ShortcutError> {
        let Some(next) = next else {
            // Cleared: dictation still starts from the menu bar.
            if let (Some(id), Some(services)) = (self.shortcut_id.take(), &self.services) {
                services.handle.unregister_shortcut(id).ok();
            }
            self.shortcut_refused = None;
            self.change(|s| s.shortcut.clear());
            return Ok(());
        };
        if self.shortcut_id.is_some() && self.settings.shortcut.parse().is_ok_and(|current: Shortcut| current == *next) {
            return Ok(()); // Registering it again would conflict with ourselves.
        }
        self.register(next)?;
        self.shortcut_refused = None;
        let next = next.to_string();
        self.change(|s| s.shortcut = next);
        Ok(())
    }

    /// Takes the new shortcut before letting the old one go, so a refusal leaves dictation working.
    pub fn register(&mut self, shortcut: &Shortcut) -> Result<(), ShortcutError> {
        let Some(services) = &self.services else { return Ok(()) };
        let registered = if rune::is_headless() {
            // A scripted shortcut only ever goes down, so each one is a tap.
            services.handle.register_shortcut(shortcut.clone(), Yono::toggle)
        } else {
            services.handle.register_hold_shortcut(shortcut.clone(), |s: &mut Yono, event, tx| {
                if event.phase == ShortcutPhase::Released {
                    macos::shortcut_released();
                }
                s.feed(if event.phase == ShortcutPhase::Pressed { Input::Press } else { Input::Release }, tx);
            })
        };
        self.shortcut_owner = registered.is_err().then(|| services.handle.shortcut_owner(shortcut)).flatten();
        let old = self.shortcut_id.replace(registered?);
        if let Some(old) = old {
            services.handle.unregister_shortcut(old).ok();
        }
        Ok(())
    }

    /// Takes the shortcut from Settings at launch, or says in the window why it can't.
    fn register_saved(&mut self) {
        let Some(shortcut) = self.recorder.shortcut().cloned() else { return };
        let Err(error) = self.register(&shortcut) else { return };
        eprintln!("yono: {shortcut} is not available: {error}");
        self.shortcut_refused = Some(match (&self.shortcut_owner, error) {
            (Some(owner), _) => format!("{owner} already uses it."),
            (None, ShortcutError::Conflict) => "Another app already uses it.".into(),
            (None, error) => format!("macOS refused it: {error}."),
        });
    }

    pub fn change_login(&mut self, on: bool) {
        let Some(services) = &self.services else { return };
        let handle = services.handle.clone();
        std::thread::spawn(move || {
            let status = rune::set_login_item(on).unwrap_or_else(|_| rune::login_item_status());
            handle.update(move |s, _| s.login = status);
        });
    }

    pub fn load_devices(&self) {
        let Some(services) = self.services.as_ref().filter(|_| !rune::is_headless()) else { return };
        let handle = services.handle.clone();
        std::thread::spawn(move || {
            let (devices, login) = (rune::list_audio_input_devices(), rune::login_item_status());
            handle.update(move |s, _| {
                s.devices = devices;
                s.login = login;
            });
        });
    }

    pub fn ask_for_microphone(&mut self, _: &mut Tx) {
        if self.permissions.microphone != MicPermission::Undetermined {
            self.open_privacy(Permission::Microphone);
        } else if let Some(services) = &self.services {
            let handle = services.handle.clone();
            Recorder::request_permission(move |microphone| handle.update(move |s, _| s.permissions.microphone = microphone));
        }
    }

    pub fn ask_to_paste(&mut self, _: &mut Tx) {
        macos::ask_to_paste();
        self.open_privacy(Permission::Accessibility);
    }

    /// Not `Tx::open_url`, which refuses links into System Settings.
    fn open_privacy(&mut self, permission: Permission) {
        if let Err(e) = rune::privacy::open_privacy_settings(permission) {
            eprintln!("yono: {e}");
            self.show_status(Some("Open System Settings, then Privacy & Security.".into()));
        }
    }

    /// Adds what is in the field: one word or name, or several with commas between them. Those that
    /// don't fit stay in the field.
    pub fn add_words(&mut self) {
        let typed = self.new_word.text.clone();
        let mut left = Vec::new();
        self.change(|s| {
            for word in typed.split([',', '\n']) {
                let word = word.split_whitespace().collect::<Vec<_>>().join(" ");
                if word.is_empty() {
                    continue;
                }
                // Added again: maybe with other capitals.
                s.words.retain(|w| w.to_lowercase() != word.to_lowercase());
                if s.words.len() < MOST_WORDS { s.words.insert(0, word) } else { left.push(word) }
            }
        });
        self.new_word = TextEdit::new(left.join(", "));
    }

    pub fn add_replacement(&mut self) {
        let (from, to) = (self.new_from.text.trim().to_owned(), self.new_to.text.trim().to_owned());
        if from.is_empty() || to.is_empty() {
            return;
        }
        self.change(|s| {
            s.replacements.retain(|r| !r.from.eq_ignore_ascii_case(&from));
            s.replacements.insert(0, Replacement { from, to });
        });
        self.new_from = TextEdit::new("");
        self.new_to = TextEdit::new("");
    }

    // Apps

    /// The menu to add one from is about to open.
    pub fn load_apps(&mut self) {
        if !rune::is_headless() {
            self.open_apps = macos::open_apps();
        }
    }

    pub fn add_app(&mut self, id: &str) {
        let Some((id, name)) = self.open_apps.iter().find(|(i, _)| i == id).cloned() else { return };
        self.change(|s| {
            s.apps.retain(|a| a.id != id);
            // What most people add one for.
            s.apps.insert(0, AppRule { id, name, style: Style::Open, typing: None });
        });
    }

    pub fn change_app(&mut self, id: &str, f: impl FnOnce(&mut AppRule)) {
        self.change(|s| {
            if let Some(app) = s.apps.iter_mut().find(|a| a.id == id) {
                f(app);
            }
        });
    }

    // History

    /// Indexes into `history` that match the search.
    pub fn found(&self) -> Vec<usize> {
        let query = self.search.text.trim().to_lowercase();
        (0..self.history.len()).filter(|&i| query.is_empty() || self.history[i].text.to_lowercase().contains(&query)).collect()
    }

    pub fn copy(&mut self, id: u64, tx: &mut Tx) {
        if let Some(entry) = self.history.iter().find(|e| e.id == id) {
            tx.copy(entry.text.clone());
            self.copied = Some((id, tx.clock()));
            tx.request_poll();
        }
    }

    pub fn delete(&mut self, id: u64) {
        self.history.retain(|e| e.id != id);
        self.save_history();
    }

    fn save_history(&self) {
        if let Some(store) = self.store() {
            store.save_history(&self.history);
        }
    }

    fn store(&self) -> Option<&Store> {
        self.services.as_ref()?.store.as_ref()
    }
}

pub fn setup(s: &mut Yono, _: Waker) {
    let Some(services) = &s.services else { return };
    // The system takes shortcuts only once the app loop runs, which is after setup returns.
    services.handle.update(|s, _| s.register_saved());
    s.load_devices();
}

pub fn poll(s: &mut Yono, now: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    if !s.permissions.complete() && !rune::is_headless() {
        if now >= s.next_permission_check {
            s.next_permission_check = now + PERMISSION_CHECK;
            let fresh = Permissions::read();
            changed |= fresh != s.permissions;
            s.permissions = fresh;
        }
        tx.wake_at(s.next_permission_check);
    }
    if let Some(take) = &s.take {
        if take.is_lost() {
            s.feed(Input::MicLost, tx);
            s.show_status(Some("The microphone was disconnected.".into()));
            changed = true;
        } else {
            tx.wake_after(MICROPHONE_CHECK);
        }
    }
    if let Some((_, at)) = s.copied {
        if now - at >= COPIED {
            s.copied = None;
            changed = true;
        } else {
            tx.wake_at(at + COPIED);
        }
    }
    if s.page == Page::History && !s.history.is_empty() {
        if now >= s.next_age_check {
            s.next_age_check = now + AGE_CHECK;
            s.now = store::now().max(s.now);
            changed = true;
        }
        tx.wake_after(Duration::from_secs_f64((s.next_age_check - now).max(0.1)));
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_added_once_and_only_as_many_as_fit() {
        let mut s = Yono::new(Settings::default(), Vec::new());
        let mut add = |text: &str| {
            s.new_word = TextEdit::new(text);
            s.add_words();
            (s.settings.words.clone(), s.new_word.text.to_string())
        };
        assert_eq!(add(" , "), (vec![], String::new()));
        assert_eq!(add("github, Claude  Code,"), (vec!["Claude Code".into(), "github".into()], String::new()));
        assert_eq!(add("GitHub").0, ["GitHub", "Claude Code"]);
        let many: Vec<_> = (0..MOST_WORDS).map(|i| format!("w{i}")).collect();
        let (words, left) = add(&many.join(","));
        assert_eq!((words.len(), left), (MOST_WORDS, format!("w{}, w{}", MOST_WORDS - 2, MOST_WORDS - 1)));
        assert_eq!(add("CLAUDE CODE").0[0], "CLAUDE CODE", "a full list still takes a new spelling");
    }
}
