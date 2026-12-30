//! Yono: hold a key, speak, and the text lands at your cursor. Speech never leaves the Mac.

#[cfg(not(target_os = "macos"))]
compile_error!("Yono runs on macOS only for now: src/macos.rs is the part to port.");

mod app;
mod dictionary;
mod engine;
mod macos;
mod memory;
mod mic;
mod names;
mod packs;
mod pill;
mod screen;
mod session;
mod store;
mod text;
mod ui;

use std::cell::{Cell, RefCell};
use std::process::ExitCode;
use std::rc::Rc;

use rune::{App, AppHandle, AppSpec, Chrome, DisplayTarget, MicPermission, OverlayOptions, OverlaySpec, ScreenEdge, Tray, TrayEvent, TrayIcon, TrayItem, TraySpec};

use app::{Page, Permissions, Services, Yono};
use pill::{Mode, Pill};
use session::Status;
use store::{Entry, Settings, Store};
use text::Replacement;

#[global_allocator]
static MEMORY: memory::Frugal = memory::Frugal;

const APP_ID: &str = "app.yono.Yono";
/// Under the menu bar, which is tallest beside a notch. Whatever is being written is further down.
const PILL_MARGIN: f32 = 30.0;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("transcribe") => return transcribe(args),
        Some("reach") => return reach(args),
        _ => {}
    }
    run();
    ExitCode::SUCCESS
}

fn run() {
    let headless = rune::is_headless();
    let store = (!headless || std::env::var_os("YONO_DATA_DIR").is_some()).then(Store::open);
    let settings = store.as_ref().and_then(Store::settings).unwrap_or_default();
    let history = store.as_ref().map(Store::history).unwrap_or_default();
    let first = settings.languages.iter().find(|l| settings.language == store::AUTOMATIC || **l == settings.language).cloned().unwrap_or_default();
    let models = store.as_ref().map_or_else(|| packs::Folder("/nonexistent".into()), Store::models);
    models.tidy();
    let mut state = Yono::new(settings, history);

    let spec = AppSpec::<Yono> {
        min_size: Some((620.0, 420.0)),
        scenes: SCENES,
        setup: Some(app::setup),
        poll: Some(app::poll),
        ..AppSpec::without_init("Yono", (760.0, 540.0), ui::view)
    };
    let mut app = App::new(spec)
        .accessory()
        .keep_running()
        .windowless_at_login()
        // In the Dock while the window is there (see `open`). Without it, Yono is only in the menu bar.
        .on_close(|s, _| {
            if let Some(services) = &s.services {
                services.handle.set_dock_icon(false);
            }
        })
        // Opened again from Finder or Spotlight: Rune leaves a menu bar app's closed window closed.
        .on_reopen(|s, _, _| {
            if let Some(services) = &s.services {
                open(&services.handle);
            }
            true
        })
        .allow_unmodified_shortcuts() // Escape, while there is something to cancel.
        .chrome(Chrome { full_size_content: true, traffic_lights: Some((18.0, 20.0)), drag_regions: true });
    let handle = app.handle();
    let started = handle.clone();
    app = app.on_ready(move |_| {
        // Not when macOS started Yono at login, without a window.
        if started.is_visible() {
            started.set_dock_icon(true);
        }
    });

    let pill = app.overlay(
        OverlaySpec::new("yono-pill", pill::SIZE, pill::view)
            .edge(ScreenEdge::Top)
            .margin(PILL_MARGIN)
            .options(OverlayOptions { display: DisplayTarget::UnderPointer, prewarm: true, ..OverlayOptions::default() })
            .animate_reveal()
            .poll(pill::poll)
            .scenes(PILL_SCENES),
        Pill::default(),
    );
    let attached = pill.clone();
    pill.update(move |p, _| p.attach(attached));

    let tray = Rc::new(RefCell::new(None));
    if !headless {
        *tray.borrow_mut() = menu_bar(&handle, &state.settings);
    }
    let shown = tray.clone();
    let was_listening = Cell::new(false);
    state.services = Some(Services {
        handle,
        pill,
        engine: engine::Engine::start(models, first),
        paster: macos::Paster::start(),
        store,
        on_status: Box::new(move |status, settings| {
            if let Some(tray) = shown.borrow().as_ref() {
                Tray::set_menu(tray, tray_menu(status, settings));
                let listening = matches!(status, Status::Recording { .. });
                if was_listening.replace(listening) != listening {
                    let what = if listening { "Yono is listening" } else { "Yono" };
                    tray.set_tooltip(what);
                    tray.set_accessibility_label(what);
                    tray.set_icon(tray_icon(listening)).ok();
                }
            }
        }),
    });
    app.with_state(state).run();
    drop(tray.borrow_mut().take());
}

/// Shows the window, and Yono in the Dock with it.
fn open(handle: &AppHandle<Yono>) {
    handle.set_dock_icon(true);
    handle.open();
}

fn menu_bar(handle: &AppHandle<Yono>, settings: &Settings) -> Option<Tray> {
    let handle = handle.clone();
    let spec = TraySpec::new(APP_ID, "Yono", tray_icon(false)).tooltip("Yono").menu(tray_menu(Status::Idle, settings));
    let tray = Tray::new(spec, move |event| match event {
        TrayEvent::Activate { .. } => open(&handle),
        TrayEvent::Menu(id) => match id.as_str() {
            "dictate" => handle.update(|s, tx| s.toggle_from_menu(tx)),
            "paste" => handle.update(|s, _| s.paste_last()),
            "open" => open(&handle),
            "quit" => handle.quit(),
            id => {
                if let Some(code) = id.strip_prefix(LANGUAGE).map(str::to_owned) {
                    handle.update(move |s, _| s.choose_language(&code));
                }
            }
        },
        _ => {}
    });
    tray.inspect_err(|e| eprintln!("yono: no menu bar icon: {e}")).ok()
}

/// Starts the id of a language in the menu bar.
const LANGUAGE: &str = "language:";

fn tray_menu(status: Status, settings: &Settings) -> Vec<TrayItem> {
    let recording = matches!(status, Status::Recording { .. });
    let mut dictate = TrayItem::action("dictate", if recording { "Finish Dictation" } else { "Start Dictation" });
    if let Ok(shortcut) = settings.shortcut.parse() {
        dictate = dictate.key_equivalent(shortcut);
    }
    let mut items = vec![
        dictate,
        TrayItem::action("paste", "Paste Last Dictation"),
        TrayItem::Separator,
    ];
    if settings.languages.len() > 1 {
        let all = std::iter::once(store::AUTOMATIC).chain(settings.languages.iter().map(String::as_str));
        items.extend(all.map(|code| {
            let name = if code == store::AUTOMATIC { "Automatic Language" } else { packs::name_of(code) };
            TrayItem::check(format!("{LANGUAGE}{code}"), name, settings.language == code)
        }));
        items.push(TrayItem::Separator);
    }
    items.extend([TrayItem::action("open", "Open Yono"), TrayItem::action("quit", "Quit Yono")]);
    items
}

/// Five round bars, the pill in miniature. macOS tints them for the menu bar, except while
/// listening: then they sit on a bright badge that can't be missed.
fn tray_icon(listening: bool) -> TrayIcon {
    const SIZE: usize = 44;
    const BARS: [f32; 5] = [5.0, 10.0, 14.0, 10.0, 5.0];
    /// How much of a pixel is inside a rounded box around the centre `(cx, cy)`.
    fn inside((x, y): (f32, f32), (cx, cy): (f32, f32), (half_w, half_h): (f32, f32), radius: f32) -> f32 {
        let (dx, dy) = (((x - cx).abs() - half_w + radius).max(0.0), ((y - cy).abs() - half_h + radius).max(0.0));
        (radius + 0.5 - dx.hypot(dy)).clamp(0.0, 1.0)
    }
    /// `pill::VOICE` in sRGB.
    const BADGE: [f32; 3] = [247.0, 195.0, 35.0];
    const INK: f32 = 24.0;
    let mut pixels = vec![0u8; SIZE * SIZE * 4];
    for (i, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let at = ((i % SIZE) as f32 + 0.5, (i / SIZE) as f32 + 0.5);
        let bars = (0u8..).zip(BARS).map(|(b, half)| inside(at, (8.0 + 7.0 * f32::from(b), 22.0), (2.0, half), 2.0)).fold(0.0, f32::max);
        if listening {
            for (value, badge) in pixel.iter_mut().zip(BADGE) {
                *value = (badge + (INK - badge) * bars) as u8;
            }
            pixel[3] = (inside(at, (22.0, 22.0), (22.0, 19.0), 10.0) * 255.0) as u8;
        } else {
            pixel[3] = (bars * 255.0) as u8;
        }
    }
    TrayIcon::rgba(SIZE as u32, SIZE as u32, pixels).template(!listening)
}

/// `yono reach FILE PID...`: how much Yono can read of these apps, without what it says. Accessibility goes by who
/// started a program, so: `open -n -a Yono --args reach FILE PID...`
fn reach(args: impl Iterator<Item = String>) -> ExitCode {
    let mut args = args;
    let (Some(file), mut out) = (args.next(), String::new()) else { return ExitCode::from(2) };
    for pid in args.filter_map(|pid| pid.parse().ok()) {
        let start = std::time::Instant::now();
        let seen = screen::read(pid);
        let words: usize = seen.iter().map(|(text, _)| text.split_whitespace().count()).sum();
        let (took, start) = (start.elapsed(), std::time::Instant::now());
        let cursor = screen::around(pid)
            .map_or("no cursor".to_owned(), |(before, after)| format!("{} characters before the cursor and {} after", before.chars().count(), after.chars().count()));
        out += &format!("{pid}: {} texts, {words} words, in {took:?}; {cursor}, in {:?}\n", seen.len(), start.elapsed());
    }
    if std::fs::write(file, out).is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

/// `yono transcribe FILE... [--language ru | --language en,ru] [--words Yono,Rune] [--screen TEXTFILE]`
fn transcribe(args: impl Iterator<Item = String>) -> ExitCode {
    let (mut files, mut language, mut words, mut seen) = (Vec::new(), "en".to_owned(), Vec::new(), screen::Seen::new());
    let mut args = args;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--language" => language = args.next().unwrap_or(language),
            "--words" => words = args.next().unwrap_or_default().split(',').map(|w| w.trim().to_owned()).collect(),
            "--screen" => seen.extend(args.next().and_then(|f| std::fs::read_to_string(f).ok()).map(|text| (text, 1.0))),
            _ => files.push(arg),
        }
    }
    if files.is_empty() {
        eprintln!("usage: yono transcribe FILE... [--language CODE | --language CODE,CODE] [--words WORD,WORD] [--screen TEXTFILE]");
        return ExitCode::from(2);
    }
    let run = || -> Result<(), String> {
        let languages: Vec<String> = language.split(',').map(str::to_owned).collect();
        let mut models = engine::Library::new(Store::open().models());
        for file in &files {
            let samples = mic::read_wav(file)?;
            let spoken = if languages.len() > 1 { models.detect(&samples, &languages)? } else { Some(language.clone()) };
            let transcribe = |l: String| {
                let model = models.get(&l)?;
                engine::transcribe(&model, &samples, &l, &names::Names::new(&words, &seen, &model, &l))
            };
            let text = spoken.map(transcribe).transpose()?;
            println!("{}", text.unwrap_or_default());
        }
        Ok(())
    };
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("yono: {e}");
            ExitCode::FAILURE
        }
    }
}

/// A state to start in, by name.
type Scene<S> = (&'static str, fn(&mut S));

/// States for `--scene`, to look at every screen without a microphone.
const SCENES: &[Scene<Yono>] = &[
    ("history", sample),
    ("first-run", |s| s.permissions = Permissions { microphone: MicPermission::Undetermined, paste: false }),
    ("half-allowed", |s| {
        sample(s);
        s.permissions = Permissions { microphone: MicPermission::Granted, paste: false };
    }),
    ("shortcut-refused", |s| {
        sample(s);
        s.shortcut_refused = Some("Hex already uses it.".into());
    }),
    ("words", |s| {
        s.page = Page::Words;
        s.settings.words = ["Claude Code", "Coolify", "Kubernetes", "PostgreSQL"].map(str::to_owned).to_vec();
    }),
    ("replacements", |s| {
        sample(s);
        s.page = Page::Replacements;
    }),
    ("languages", |s| {
        s.page = Page::Languages;
        s.settings.languages = ["en", "ru", "fr"].map(str::to_owned).to_vec();
        s.settings.language = store::AUTOMATIC.into();
    }),
    ("languages-one", |s| s.page = Page::Languages),
    ("languages-fetching", |s| {
        s.page = Page::Languages;
        s.fetching.push(app::Fetching::sample("fr", 0.42));
        s.fetch_failed = Some(("ja", "The download failed. Check your connection and try again.".into()));
    }),
    ("settings", |s| s.page = Page::Settings),
    ("settings-menu", |s| {
        s.page = Page::Settings;
        s.settings.typing = store::Typing::Instant;
        s.menu = Some("typing");
    }),
];

const PILL_SCENES: &[Scene<Pill>] = &[
    ("opening", |p| p.pose(Mode::Opening)),
    ("listening", |p| p.pose(Mode::Listening { hands_free: false })),
    ("transcribing", |p| p.pose(Mode::Transcribing)),
    ("notice", |p| p.pose(Mode::Notice("Copied. Press ⌘V to paste it.".into()))),
];

fn sample(s: &mut Yono) {
    let said = [
        (20, "Can you move the design review to Thursday afternoon? I'll send the updated notes before lunch."),
        (14 * 60, "Rebase my branch onto main, then run the tests again."),
        (
            3 * 3600,
            "The first thing I want to cover is the release schedule. We planned to ship on Monday, but two bugs are still open, and I would rather wait a day than ship something broken.",
        ),
        (26 * 3600, "Book a room for 12 people next Wednesday at 3:30."),
    ];
    s.now = store::now();
    s.history = said.iter().zip(1..).map(|(&(ago, text), id)| Entry { id, at: s.now - ago, text: text.into() }).collect();
    let rule = |from: &str, to: &str| Replacement { from: from.into(), to: to.into() };
    s.settings = Settings { replacements: vec![rule("postger's", "Postgres"), rule("tiny ASR", "tinyasr")], ..Settings::default() };
}
