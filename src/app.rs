//! Yono's state, and everything that changes it.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::path::PathBuf;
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
use crate::learn::{self, Correction};
use crate::packs::{self, Download, Pack};
use crate::pill::{Mode, Pill};
use crate::screen::{self, Seen};
use crate::session::{Effect, Input, Said, Session, Status};
use crate::store::{self, AUTOMATIC, AppRule, Entry, Settings, Store, Typing};
use crate::text::{self, Edit, Replacement, Style, Typed};
use crate::update::{self, Release, Update};

/// How often to look for a permission granted in System Settings.
const PERMISSION_CHECK: f64 = 1.0;
/// How often to look whether the microphone is still there.
const MICROPHONE_CHECK: Duration = Duration::from_millis(500);
/// How often "5 min ago" moves on.
const AGE_CHECK: f64 = 30.0;
/// Bytes of earlier dictations that "scratch that" can go back.
const WRITTEN: usize = 4000;
/// Dictations that may still be corrected.
const RECENT: usize = 5;
/// Corrections to offer at a time.
const OFFERS: usize = 5;
/// The clipboard gets its old contents back before Yono ends for an update.
const BEFORE_RESTART: Duration = Duration::from_secs(2);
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

type OnStatus = Box<dyn Fn(&Yono)>;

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
    /// Names to add to My Words, from what the user corrected.
    pub offers: Vec<Correction>,
    pub update: Update,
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
    /// The last dictations as they were written, for corrections.
    recent: Vec<String>,
    /// Goes up with each dictation, so that nobody goes on watching the one before.
    watched: Arc<AtomicU64>,
    fetches: u64,
    listening: bool,
    shortcut_id: Option<ShortcutId>,
    escape_ids: Vec<ShortcutId>,
    next_permission_check: f64,
    next_age_check: f64,
}

/// Escape alone, and with what is held down for `shortcut`.
fn escapes(shortcut: &str) -> impl Iterator<Item = Shortcut> {
    let held = shortcut.rsplit_once('+').map(|(held, _)| format!("{held}+escape"));
    std::iter::once("escape".to_owned()).chain(held).filter_map(|s| s.parse().ok())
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
            offers: Vec::new(),
            update: Update::default(),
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
            recent: Vec::new(),
            watched: Arc::default(),
            fetches: 0,
            listening: false,
            shortcut_id: None,
            escape_ids: Vec::new(),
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
            self.drop_dictations();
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

    /// Deletes again what was typed. In History it can still be found.
    fn drop_dictations(&mut self) {
        let dropped = std::mem::take(&mut self.dictations);
        if let Some(services) = &self.services {
            services.paster.cancel(self.takes, dropped.iter().map(|d| d.take).min());
        }
        for d in dropped {
            self.remember(d.style.write(d.typed.into_text().trim()));
        }
    }

    fn start_take(&mut self) {
        let Some(services) = &self.services else { return };
        self.takes += 1;
        self.watched.fetch_add(1, Ordering::Relaxed);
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
        self.watch(&written);
        self.remember(written);
    }

    /// Puts `text` in History.
    fn remember(&mut self, text: String) {
        if text.is_empty() {
            return;
        }
        self.now = store::now();
        if self.settings.keep_days != Some(0) {
            let id = self.history.iter().map(|e| e.id).max().unwrap_or(0) + 1;
            self.history.insert(0, Entry { id, at: self.now, text });
        }
        store::prune(&mut self.history, self.settings.keep_days, self.now);
        self.save_history();
    }

    /// Looks for a while whether the user corrects a name in what was just written.
    fn watch(&mut self, written: &str) {
        self.recent.insert(0, written.to_owned());
        self.recent.truncate(RECENT);
        let Some(services) = self.services.as_ref().filter(|_| self.settings.learn && self.permissions.paste) else { return };
        let (handle, mine) = (services.handle.clone(), self.watched.load(Ordering::Relaxed));
        learn::watch(self.recent.clone(), self.watched.clone(), mine, move |found| handle.update(move |s, _| s.offer(found)));
    }

    /// Asks whether to listen for a word that the user corrected.
    fn offer(&mut self, found: Correction) {
        let same = |w: &String| w.to_lowercase() == found.word.to_lowercase();
        let known = self.settings.words.contains(&found.word) || self.settings.unwanted.iter().any(same);
        if !self.settings.learn || known || self.offers.iter().any(|o| same(&o.word)) {
            return;
        }
        let notice = format!("Add \u{201c}{}\u{201d} to My Words? It's in the menu bar.", found.word);
        self.offers.insert(0, found);
        self.offers.truncate(OFFERS);
        self.show_status((self.session.status() == Status::Idle).then_some(notice));
    }

    /// Adds an offered word to My Words, or never offers it again.
    pub fn answer_offer(&mut self, word: &str, add: bool) {
        self.offers.retain(|o| o.word != word);
        let word = word.to_owned();
        self.change(|s| {
            if !add {
                s.unwanted.push(word);
            } else if s.words.len() < MOST_WORDS {
                s.words.retain(|w| w.to_lowercase() != word.to_lowercase());
                s.words.insert(0, word);
            }
        });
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
        (services.on_status)(self);
        // Escape belongs to other apps except while there is something to cancel.
        if status == Status::Idle {
            for id in self.escape_ids.drain(..) {
                services.handle.unregister_shortcut(id).ok();
            }
            self.restart_soon();
        } else if self.escape_ids.is_empty() {
            for escape in escapes(&self.settings.shortcut) {
                let registered = services.handle.register_shortcut(escape, |s: &mut Yono, tx| s.feed(Input::Cancel, tx));
                self.escape_ids.extend(registered.inspect_err(|e| eprintln!("yono: Escape can't cancel: {e}")).ok());
            }
        }
    }

    pub fn status(&self) -> Status {
        self.session.status()
    }

    fn refresh_menu(&self) {
        if let Some(services) = &self.services {
            (services.on_status)(self);
        }
    }

    // Updates

    /// Looks for a new version. Unasked, only once a day, and not a word when that fails.
    pub fn look_for_update(&mut self, asked: bool) {
        let due = self.settings.updates && store::now().saturating_sub(self.settings.looked_for_update) >= store::DAY;
        if self.update.is_busy() || !(asked || due) {
            return;
        }
        let Some(services) = &self.services else { return };
        let handle = services.handle.clone();
        if asked {
            self.update = Update::Looking;
        }
        std::thread::spawn(move || {
            let found = update::look();
            handle.update(move |s, _| s.looked(found, asked));
        });
    }

    fn looked(&mut self, found: Result<Option<Release>, String>, asked: bool) {
        // The user may have asked in the meantime.
        if !asked && self.update.is_busy() {
            return;
        }
        if found.is_ok() {
            self.change(|s| s.looked_for_update = store::now());
        }
        self.update = match found {
            Ok(Some(release)) => Update::Found(release),
            Ok(None) => Update::Newest,
            Err(why) if asked => Update::Failed(why),
            Err(_) => return,
        };
        self.refresh_menu();
    }

    /// Downloads the version that was found, puts it in the place of this one and starts it.
    pub fn get_update(&mut self) {
        let Update::Found(release) = &self.update else { return };
        let release = release.clone();
        let Some(services) = &self.services else { return };
        let app = match update::my_app() {
            Ok(app) => app,
            Err(why) => return self.update = Update::Failed(why),
        };
        let zip = self.store().map_or_else(|| std::env::temp_dir().join("Yono.zip"), Store::update);
        self.fetches += 1;
        let (id, part, done) = (self.fetches, services.handle.clone(), services.handle.clone());
        let _download = packs::download(
            zip.clone(),
            release.source(),
            move |now| {
                part.update(move |s, _| {
                    if let Update::Fetching { id: current, part, .. } = &mut s.update
                        && *current == id
                    {
                        *part = now;
                    }
                });
            },
            move |result| done.update(move |s, _| s.update_fetched(id, result, zip, app)),
        );
        self.update = Update::Fetching { id, release, part: 0.0, _download };
        self.refresh_menu();
    }

    fn update_fetched(&mut self, id: u64, result: Result<(), String>, zip: PathBuf, app: PathBuf) {
        // A stopped one is no longer here.
        let release = match &self.update {
            Update::Fetching { id: current, release, .. } if *current == id => release.clone(),
            _ => return,
        };
        if let Err(why) = result {
            return self.update = Update::Failed(why);
        }
        self.update = Update::Installing;
        let Some(services) = &self.services else { return };
        let handle = services.handle.clone();
        std::thread::spawn(move || {
            let result = update::install(&zip, &app, &release);
            handle.update(move |s, _| {
                s.update = result.map_or_else(Update::Failed, |()| Update::Installed(app));
                s.restart_soon();
            });
        });
    }

    /// Stops the download. The version stays on offer.
    pub fn stop_update(&mut self) {
        if let Update::Fetching { release, .. } = &self.update {
            self.update = Update::Found(release.clone());
            self.refresh_menu();
        }
    }

    /// Starts the new version, but never in the middle of a dictation.
    fn restart_soon(&self) {
        let (Update::Installed(_), Some(services)) = (&self.update, &self.services) else { return };
        let handle = services.handle.clone();
        std::thread::spawn(move || {
            std::thread::sleep(BEFORE_RESTART);
            handle.update(|s, _| {
                if s.session.status() != Status::Idle {
                    return; // `show_status` calls this again.
                }
                if let (Update::Installed(app), Some(services)) = (std::mem::take(&mut s.update), &s.services) {
                    update::open_after_me(&app);
                    services.handle.quit();
                }
            });
        });
    }

    // Settings

    /// Applies a change and saves it.
    pub fn change(&mut self, f: impl FnOnce(&mut Settings)) {
        f(&mut self.settings);
        if let Some(store) = self.store() {
            store.save_settings(&self.settings);
        }
        self.refresh_menu();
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
            folder.path(pack),
            pack.into(),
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
    let handle = services.handle.clone();
    if !rune::is_headless() {
        update::remind(move || handle.update(|s, _| s.look_for_update(false)));
    }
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
    fn a_cancelled_dictation_stays_in_history() {
        let mut s = Yono::new(Settings::default(), Vec::new());
        let dictation = |take, typed: Typed| Dictation { take, job: None, typing: Typing::Instant, style: Style::Usual, typed };
        s.dictations.push(dictation(1, Typed::new(Style::Usual)));
        s.drop_dictations();
        assert!(s.history.is_empty(), "nothing was typed");
        let mut typed = Typed::new(Style::Usual);
        typed.sentence("Can you move it?");
        s.dictations.push(dictation(2, typed));
        s.drop_dictations();
        assert_eq!((s.history[0].text.as_str(), s.dictations.len()), ("Can you move it?", 0));
    }

    #[test]
    fn a_word_is_offered_once_and_a_refusal_lasts() {
        let mut s = Yono::new(Settings::default(), Vec::new());
        let offer = |s: &mut Yono, word: &str| {
            s.offer(Correction { word: word.into(), heard: "x".into() });
            s.offers.iter().map(|o| o.word.clone()).collect::<Vec<_>>()
        };
        offer(&mut s, "Coolify");
        assert_eq!(offer(&mut s, "Coolify"), ["Coolify"]);
        assert_eq!(offer(&mut s, "Umbrel"), ["Umbrel", "Coolify"]);
        s.answer_offer("Coolify", true);
        s.answer_offer("Umbrel", false);
        assert_eq!((s.settings.words.clone(), s.offers.len()), (vec!["Coolify".to_owned()], 0));
        assert!(offer(&mut s, "Coolify").is_empty() && offer(&mut s, "Umbrel").is_empty());
    }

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
