//! The window: History, Languages, My Words, Replacements, Apps and Settings.

use std::borrow::Cow;
use std::sync::Arc;

use rune::{
    Cx, El, Icon, Image, ImageCache, LoginItemStatus, MicPermission, ScrollSpec, Shortcut, ShortcutError, Transition, Tx, col, el, icon, oklch, row, text,
};
use rune_kit::shell::SidebarRow;
use rune_kit::{
    Button, ButtonVariant, IconButton, IconButtonVariant, Keybind, Kit, PaletteFocus, PaletteSeed, Progress, RadioItem, Select, SelectAppearance, SelectOption, ShortcutRecorder,
    Switch, TextInput, glyphs, shortcut_error_message,
};

use crate::app::{ACCURATE, Fetching, Page, Yono};
use crate::engine::MOST_WORDS;
use crate::large;
use crate::packs::{self, Pack};
use crate::pill::VOICE;
use crate::store::{AUTOMATIC, Entry, Settings, Store, Typing};
use crate::text::{COMMANDS, Style};
use crate::update::{MINE, Update};

const DEFAULT_MICROPHONE: &str = "default";
const KEEP: [(&str, &str, Option<u64>); 4] =
    [("0", "Nothing", Some(0)), ("7", "7 days", Some(7)), ("30", "30 days", Some(30)), ("all", "Everything", None)];

/// The key of the menu to add an app from.
pub const ADD_APP: &str = "add-app";
const AS_IN_SETTINGS: &str = "settings";
const STYLES: [(&str, Style, &str, &str); 3] = [
    ("usual", Style::Usual, "As usual", "Like everywhere else."),
    ("open", Style::Open, "No full stop at the end", "\u{201c}Sounds good. See you\u{201d}"),
    ("plain", Style::Plain, "Small letters only", "No punctuation either: \u{201c}sounds good see you\u{201d}"),
];

const TYPING: [(&str, &str, &str); 4] = [
    ("end", "When I finish", "All at once, when you stop. The most accurate."),
    ("sentence", "Sentence by sentence", "Each one as soon as you finish it."),
    ("word", "Word by word", "While you speak. Yono corrects words as it goes, so leave the cursor where it is."),
    ("instant", "Instantly", "The moment you say it. Some words change while you speak, so leave the cursor where it is."),
];

fn typing_of(id: &str) -> Typing {
    match id {
        "sentence" => Typing::BySentence,
        "word" => Typing::ByWord,
        "instant" => Typing::Instant,
        _ => Typing::AtEnd,
    }
}

static HISTORY: Icon = Icon {
    name: "yono-history",
    view: 16.0,
    body: r#"<path d="M3 4.5H13M3 8H13M3 11.5H9" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/>"#,
};
static SWAP: Icon = Icon {
    name: "yono-swap",
    view: 16.0,
    body: r#"<path d="M3 5.5H12.5M10 3L12.5 5.5L10 8M13 10.5H3.5M6 8L3.5 10.5L6 13" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};
static GLOBE: Icon = Icon {
    name: "yono-globe",
    view: 16.0,
    body: r#"<g stroke="currentColor" stroke-width="1.2" fill="none"><circle cx="8" cy="8" r="5.4"/><ellipse cx="8" cy="8" rx="2.3" ry="5.4"/><path d="M2.6 8H13.4"/></g>"#,
};
static WORDS: Icon = Icon {
    name: "yono-words",
    view: 16.0,
    body: r#"<path d="M2.5 11.5L5.75 3.5L9 11.5M3.6 8.8H7.9M11 5H13.5M11 8.25H13.5M11 11.5H13.5" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};
static APPS: Icon = Icon {
    name: "yono-apps",
    view: 16.0,
    body: r#"<path d="M3 4.4A1.4 1.4 0 0 1 4.4 3H11.6A1.4 1.4 0 0 1 13 4.4V11.6A1.4 1.4 0 0 1 11.6 13H4.4A1.4 1.4 0 0 1 3 11.6ZM3 6.25H13" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round" fill="none"/>"#,
};
static SLIDERS: Icon = Icon {
    name: "yono-sliders",
    view: 16.0,
    body: r#"<path d="M3 5H13M3 11H13" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/><circle cx="6" cy="5" r="1.7" fill="currentColor"/><circle cx="10.5" cy="11" r="1.7" fill="currentColor"/>"#,
};
static TRASH: Icon = Icon {
    name: "yono-trash",
    view: 16.0,
    body: r#"<path d="M3.5 4.5H12.5M6.5 4.5V3H9.5V4.5M4.75 4.5L5.25 13H10.75L11.25 4.5" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

fn kit(dark: bool) -> Kit {
    let grey = |light: f32| oklch(light, 0.0, 0.0);
    let voice = oklch(VOICE.0, VOICE.1, VOICE.2);
    let seed = if dark {
        PaletteSeed { bg: grey(0.205), fg: grey(0.955), accent: voice }
    } else {
        // The same green, deep enough to read on white.
        PaletteSeed { bg: grey(0.995), fg: grey(0.24), accent: oklch(0.57, 0.115, 165.0) }
    };
    let mut kit = Kit::from_palette_focus(seed, PaletteFocus::Accent);
    (kit.c.bg_contrast, kit.c.text_contrast) = if dark { (voice, grey(0.2)) } else { (seed.accent, grey(1.0)) };
    kit.ty.small = kit.ty.small.lh(16.0); // Hints run over two lines.
    kit.c.bg_deep = grey(if dark { 0.175 } else { 0.965 });
    if !dark {
        kit.c.layer_01 = grey(0.982);
        // The palette gives a switch a knob in the text colour, which reads as a hole on white.
        kit.c.knob = grey(1.0);
        kit.c.knob_on = kit.c.knob;
    }
    kit
}

pub fn view(s: &Yono, cx: &mut Cx<Yono>) -> El {
    let k = kit(cx.system_dark());
    let mut layer = Vec::new();
    let (title, action, body) = match s.page {
        Page::History => ("History", (!s.history.is_empty()).then(|| search(s, &k)), history(s, &k)),
        Page::Languages => ("Languages", None, languages(s, &k)),
        Page::Words => ("My Words", None, words(s, &k)),
        Page::Replacements => ("Replacements", None, replacements(s, &k)),
        Page::Apps => ("Apps", None, apps(s, &k, &mut layer)),
        Page::Settings => ("Settings", None, settings(s, &k, &mut layer)),
    };
    let header = row()
        .key("header")
        .w_full()
        .h(56.0)
        .px(28.0)
        .center_y()
        .justify_between()
        .window_drag()
        .child(text(title).key("title").role("heading").font(k.ty.body_medium).color(k.c.text_base))
        .children(action);
    let main = col().key("main").grow(1.0).h_full().min_w(0.0).fill(k.c.page).child(header).child(body);
    let edge = el().w(1.0).h_full().shrink_by(0.0).fill(k.c.border_weak);
    let window = row().w_full().h_full().fill(k.c.page).child(sidebar(s, &k)).child(edge).child(main);
    rune_kit::root(window, layer)
}

fn sidebar(s: &Yono, k: &Kit) -> El {
    let mut lit = k.clone();
    lit.c.icon_base = k.c.icon_accent;
    let item = |page: Page, key: &str, label: &str, icon: &'static Icon| {
        SidebarRow::new(label)
            .icon(icon)
            .height(32.0)
            .selected(s.page == page)
            .on_select(move |s: &mut Yono, _| {
                s.page = page;
                s.menu = None;
                if page == Page::Settings {
                    s.load_devices();
                }
            })
            .build(&lit)
            .key(key)
    };
    col()
        .key("sidebar")
        .w(188.0)
        .h_full()
        .shrink_by(0.0)
        .px(10.0)
        .pb(16.0)
        .gap(2.0)
        .fill(k.c.bg_deep)
        .child(el().h(52.0).w_full().window_drag())
        .child(item(Page::History, "nav-history", "History", &HISTORY))
        .child(item(Page::Languages, "nav-languages", "Languages", &GLOBE))
        .child(item(Page::Words, "nav-words", "My Words", &WORDS))
        .child(item(Page::Replacements, "nav-replacements", "Replacements", &SWAP))
        .child(item(Page::Apps, "nav-apps", "Apps", &APPS))
        .child(item(Page::Settings, "nav-settings", "Settings", &SLIDERS))
        .child(el().grow(1.0))
        .children(s.update.found().map(|version| {
            let update = Button::new(format!("Update to {version}")).variant(ButtonVariant::Contrast).on_press(|s: &mut Yono| {
                s.page = Page::Settings;
                s.get_update();
            });
            el().px(8.0).pb(16.0).child(update.build(k).key("update"))
        }))
        .child(
            col()
                .key("how")
                .px(8.0)
                .gap(8.0)
                .child(Keybind::new(&s.keycaps()).build(k))
                .child(text("Hold to talk, or tap to start and stop.").font(k.ty.small).color(k.c.text_muted).wrap()),
        )
}

/// Rows on a raised surface, with a line between them.
fn card(k: &Kit, rows: impl IntoIterator<Item = El>) -> El {
    let mut card = col().w_full().px(16.0).py(4.0).radius(k.radius.lg).fill(k.c.layer_01).border(1.0, k.c.border_weak);
    for (i, r) in rows.into_iter().enumerate() {
        if i > 0 {
            card = card.child(divider(k));
        }
        card = card.child(r);
    }
    card
}

fn heading(k: &Kit, title: &str) -> El {
    text(title.to_owned()).role("heading").font(k.ty.ui_medium).color(k.c.text_muted)
}

fn page(key: &str, k: &Kit, content: El) -> El {
    use rune_kit::ScrollBar;
    // `scroll_bar` wraps the viewport, so the content has to go in first.
    col().key(key).w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(content).scroll_bar(k)
}

// History

fn search(s: &Yono, k: &Kit) -> El {
    TextInput::new(&s.search)
        .label("Search history")
        .placeholder("Search")
        .width(Some(200.0))
        .on_edit(|s: &mut Yono| &mut s.search)
        .build(k)
        .key("search")
}

fn history(s: &Yono, k: &Kit) -> El {
    let found = s.found();
    let body = if s.history.is_empty() {
        let how = row()
            .gap(8.0)
            .center_y()
            .child(text("Click where you want to write, then hold").font(k.ty.body).color(k.c.text_muted))
            .child(Keybind::new(&s.keycaps()).build(k))
            .child(text("and speak.").font(k.ty.body).color(k.c.text_muted));
        let how = if s.keycaps().is_empty() {
            text("Choose Start Dictation in the menu bar, and speak.").font(k.ty.body).color(k.c.text_muted)
        } else {
            how
        };
        empty(k, "Nothing dictated yet", how)
    } else if found.is_empty() {
        empty(k, "No matches", text("Try fewer or different words.").font(k.ty.body).color(k.c.text_muted))
    } else {
        let kit = k.clone();
        let rows = std::rc::Rc::new(found);
        let keys = rows.clone();
        page("history", k, col().key("entries").w_full().px(16.0).pb(20.0).virtual_rows(
            rows.len(),
            72.0,
            move |s: &Yono, i| Cow::Owned(keys.get(i).and_then(|&i| s.history.get(i)).map_or_else(String::new, |e| format!("entry-{}", e.id))),
            move |s: &Yono, i| rows.get(i).and_then(|&i| s.history.get(i)).map_or_else(el, |e| entry(s, e, &kit)),
        ))
    };
    col().w_full().grow(1.0).min_h(0.0).children((!s.permissions.complete() || s.shortcut_refused.is_some()).then(|| setup_card(s, k))).child(body)
}

fn entry(s: &Yono, e: &Entry, k: &Kit) -> El {
    let id = e.id;
    let copied = s.copied.is_some_and(|(c, _)| c == id);
    let actions = row()
        .gap(2.0)
        .shrink_by(0.0)
        // Out of the way until the pointer or keyboard focus is on this one.
        .group_opacity(if copied { 1.0 } else { 0.35 }, 1.0)
        .child(
            IconButton::new(if copied { &glyphs::CHECK } else { &glyphs::COPY })
                .variant(IconButtonVariant::GhostMuted)
                .label(if copied { "Copied" } else { "Copy" })
                .help(if copied { "Copied" } else { "Copy" })
                .on_press(move |s: &mut Yono, tx: &mut Tx| s.copy(id, tx))
                .build(k)
                .key(format!("copy-{id}")),
        )
        .child(
            IconButton::new(&TRASH)
                .variant(IconButtonVariant::GhostDanger)
                .label("Delete")
                .help("Delete")
                .on_press(move |s: &mut Yono| s.delete(id))
                .build(k)
                .key(format!("delete-{id}")),
        );
    row()
        .w_full()
        .px(12.0)
        .py(12.0)
        .gap(16.0)
        .items_start()
        .radius(k.radius.md)
        .hover(k.c.hover)
        .hover_group()
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                .child(text(e.text.clone()).font(k.ty.body).color(k.c.text_base).wrap().selectable(true))
                .child(text(age(s.now.saturating_sub(e.at))).font(k.ty.small).color(k.c.text_muted)),
        )
        .child(actions)
}

fn age(seconds: u64) -> String {
    let (n, unit) = match seconds {
        0..60 => return "Just now".into(),
        60..3600 => (seconds / 60, "minute"),
        3600..86_400 => (seconds / 3600, "hour"),
        _ => (seconds / 86_400, "day"),
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

/// Yono's cloud, cut out of the app icon. Read when it is first needed.
fn cloud() -> El {
    thread_local! {
        static CLOUD: Image = {
            let image = ImageCache::new(Arc::new(|| {})).load(&include_bytes!("../assets/cloud.png")[..]);
            image.wait().inspect_err(|e| eprintln!("yono: no cloud: {e:?}")).ok();
            image
        };
    }
    CLOUD.with(|image| el().key("cloud").size(132.0, 126.0).pixels(image.pixels()))
}

fn empty(k: &Kit, title: &str, hint: El) -> El {
    col()
        .key("empty")
        .w_full()
        .grow(1.0)
        .center()
        .gap(6.0)
        .pb(56.0)
        .child(cloud())
        .child(el().h(8.0))
        .child(text(title.to_owned()).font(k.ty.body_medium).color(k.c.text_base))
        .child(hint)
}

// Permissions

fn setup_card(s: &Yono, k: &Kit) -> El {
    let step = |key: &str, title: &str, why: &str, done: bool, ask: &str, press: fn(&mut Yono, &mut Tx)| {
        let state = if done {
            row().gap(6.0).center_y().child(icon(&glyphs::CHECK, 16.0).color(k.c.success.fg)).child(text("Allowed").font(k.ty.ui).color(k.c.text_muted))
        } else {
            Button::new(ask).variant(ButtonVariant::Contrast).on_press(press).build(k).key(format!("allow-{key}"))
        };
        row()
            .key(key.to_owned())
            .w_full()
            .h(56.0)
            .center_y()
            .justify_between()
            .gap(16.0)
            .child(
                col()
                    .gap(2.0)
                    .child(text(title.to_owned()).font(k.ty.ui_medium).color(k.c.text_base))
                    .child(text(why.to_owned()).font(k.ty.small).color(k.c.text_muted)),
            )
            .child(state)
    };
    let microphone = s.permissions.microphone;
    let ask = if microphone == MicPermission::Undetermined { "Allow" } else { "Open Settings" };
    let mut steps = Vec::new();
    if let Some(why) = &s.shortcut_refused {
        steps.push(step("shortcut-refused", &format!("{} isn't working", s.keycaps().join(" ")), why, false, "Change Shortcut", |s, _| s.page = Page::Settings));
    }
    if !s.permissions.complete() {
        steps.push(step("microphone", "Microphone", "Yono listens only while you dictate.", microphone == MicPermission::Granted, ask, Yono::ask_for_microphone));
        steps.push(step("accessibility", "Accessibility", "Lets Yono paste into the app you're using.", s.permissions.paste, "Open Settings", Yono::ask_to_paste));
    }
    el().key("setup").w_full().px(28.0).pb(12.0).transition(Transition::opacity()).child(card(k, steps))
}

fn divider(k: &Kit) -> El {
    el().w_full().h(1.0).fill(k.c.border_weak)
}

// Languages

fn languages(s: &Yono, k: &Kit) -> El {
    let mine = &s.settings.languages;
    let radio = |code: &str, name: &str| {
        let chosen = code.to_owned();
        RadioItem::new(name, s.settings.language == code).key(format!("use-{code}")).on_select(move |s: &mut Yono| s.choose_language(&chosen))
    };
    let line = || row().w_full().min_h(48.0).py(8.0).gap(12.0).center_y().justify_between();
    let mut rows = Vec::new();
    if mine.len() > 1 {
        rows.push(line().child(radio(AUTOMATIC, "Automatic").description("Yono hears which one you speak.").build(k)));
    }
    rows.extend(mine.iter().map(|code| {
        let (name, removed) = (packs::name_of(code), code.clone());
        let remove = (mine.len() > 1).then(|| {
            IconButton::new(&TRASH)
                .variant(IconButtonVariant::GhostDanger)
                .label(format!("Remove {name}"))
                .on_press(move |s: &mut Yono| s.remove_language(&removed))
                .build(k)
        });
        line().key(format!("language-{code}")).child(radio(code, name).build(k)).children(remove)
    }));
    let coming = s.fetching.iter().filter(|f| f.code != ACCURATE);
    rows.extend(coming.map(|f| downloading(k, f, &format!("Downloading {}", packs::name_of(f.code))).key(format!("fetching-{}", f.code))));
    let chosen = card(k, rows).key("mine").role("radiogroup").label("Language");

    let folder = s.services.as_ref().and_then(|s| s.store.as_ref()).map(Store::models);
    let query = s.language_search.text.trim().to_lowercase();
    let others: Vec<_> = packs::languages()
        .into_iter()
        .filter(|(code, name)| {
            !mine.iter().any(|m| m == code) && !s.fetching.iter().any(|f| f.code == *code) && name.to_lowercase().contains(&query)
        })
        .collect();
    let none = others.is_empty().then(|| row().h(40.0).center_y().child(text("No other language by that name.").font(k.ty.body).color(k.c.text_muted)));
    let mut rows: Vec<El> = none.into_iter().collect();
    for (code, name) in others {
        let here = packs::of(code).is_some_and(|p| packs::bundled(p) || folder.as_ref().is_some_and(|f| f.has(p)));
        let failed = s.fetch_failed.as_ref().filter(|(c, _)| *c == code).map(|(_, why)| text(why.clone()).font(k.ty.small).color(k.c.danger.fg).wrap());
        let note = if here { "Ready to use".to_owned() } else { packs::of(code).map(size).unwrap_or_default() };
        let add = Button::new(if here { "Add" } else { "Download" })
            .variant(ButtonVariant::Ghost)
            .on_press(move |s: &mut Yono| s.add_language(code))
            .build(k)
            .label(format!("{} {name}", if here { "Add" } else { "Download" }))
            .key(format!("add-{code}"));
        rows.push(
            row()
                .key(format!("other-{code}"))
                .w_full()
                .min_h(40.0)
                .gap(12.0)
                .center_y()
                .child(col().grow(1.0).min_w(0.0).child(text(name).font(k.ty.body).color(k.c.text_base)).children(failed))
                .child(text(note).font(k.ty.small).color(k.c.text_muted))
                .child(add),
        );
    }
    let find = TextInput::new(&s.language_search)
        .label("Find a language")
        .placeholder("Find a language")
        .width(None)
        .on_edit(|s: &mut Yono| &mut s.language_search)
        .build(k)
        .key("find-language");
    page("languages", k,
        col()
            .w_full()
            .px(28.0)
            .pb(24.0)
            .child(chosen)
            .child(
                col()
                    .w_full()
                    .pt(28.0)
                    .pb(12.0)
                    .gap(4.0)
                    .child(text("Add a language").role("heading").font(k.ty.body_medium).color(k.c.text_base))
                    .child(text("Downloaded once. After that it works without internet.").font(k.ty.body).color(k.c.text_muted).wrap()),
            )
            .child(find)
            .child(el().h(12.0))
            .child(card(k, rows).key("others")),
    )
}

fn megabytes(pack: &Pack) -> f32 {
    pack.bytes as f32 / 1e6
}

fn size(pack: &Pack) -> String {
    format!("{:.0} MB", megabytes(pack))
}

/// A download, and a way to stop it.
fn downloading(k: &Kit, f: &Fetching, what: &str) -> El {
    let code = f.code;
    let stop = Button::new("Cancel").variant(ButtonVariant::Ghost).on_press(move |s: &mut Yono| s.stop_fetching(code)).build(k).key(format!("stop-{code}"));
    progress(k, what, f.part, megabytes(f.pack), stop)
}

fn progress(k: &Kit, what: &str, part: f32, of: f32, stop: El) -> El {
    row()
        .w_full()
        .min_h(48.0)
        .py(8.0)
        .gap(12.0)
        .center_y()
        .child(el().grow(1.0).child(Progress::new(Some(part)).label(what).build(k)))
        .child(text(format!("{:.0} of {of:.0} MB", part * of)).font(k.ty.small).color(k.c.text_muted))
        .child(stop)
}

// My Words

fn words(s: &Yono, k: &Kit) -> El {
    let mine = &s.settings.words;
    let full = mine.len() >= MOST_WORDS;
    let ready = !s.new_word.text.trim().is_empty();
    let add = row()
        .key("add-word-row")
        .w_full()
        .h(52.0)
        .gap(12.0)
        .center_y()
        .child(
            el().grow(1.0).child(
                TextInput::new(&s.new_word)
                    .label("Add a word or name")
                    .placeholder("Add a word or name")
                    .width(None)
                    .on_edit(|s: &mut Yono| &mut s.new_word)
                    .on_submit(|s: &mut Yono, _: &mut Tx| s.add_words())
                    .build(k)
                    .key("word"),
            ),
        )
        .child(Button::new("Add").variant(ButtonVariant::Contrast).disabled(!ready).on_press(|s: &mut Yono| s.add_words()).build(k).key("add-word"));
    let rows = mine.iter().map(|word| {
        let removed = word.clone();
        row()
            .key(format!("word-{word}"))
            .w_full()
            .h(44.0)
            .gap(12.0)
            .center_y()
            .child(text(word.clone()).font(k.ty.body).color(k.c.text_base).truncate().grow(1.0))
            .child(
                IconButton::new(&TRASH)
                    .variant(IconButtonVariant::GhostDanger)
                    .label(format!("Delete {word}"))
                    .on_press(move |s: &mut Yono| s.change(|s| s.words.retain(|w| *w != removed)))
                    .build(k),
            )
    });
    let on = s.settings.screen_names;
    let screen = line(
        k,
        "Names on screen",
        Some("Yono also listens for names in the window you write in. What it reads stays on this Mac and is never saved."),
        Switch::new(on)
            .label("Names on screen")
            .hide_label()
            .flat()
            .on_toggle(move |s: &mut Yono| s.change(|s| s.screen_names = !on))
            .build(k)
            .key("screen-names"),
    );
    let on = s.settings.learn;
    let learn = line(
        k,
        "Learn from corrections",
        Some("When you put a name right after dictating it, Yono offers to add it here. Nothing else you write is kept."),
        Switch::new(on)
            .label("Learn from corrections")
            .hide_label()
            .flat()
            .on_toggle(move |s: &mut Yono| s.change(|s| s.learn = !on))
            .build(k)
            .key("learn"),
    );
    let offers = s.offers.iter().map(|o| {
        let (added, dropped) = (o.word.clone(), o.word.clone());
        line(
            k,
            &o.word,
            Some(&format!("Yono wrote \u{201c}{}\u{201d}.", o.heard)),
            row()
                .gap(4.0)
                .shrink_by(0.0)
                .child(Button::new("No").variant(ButtonVariant::Ghost).on_press(move |s: &mut Yono| s.answer_offer(&dropped, false)).build(k).label(format!("Don't add {}", o.word)).key(format!("drop-{}", o.word)))
                .child(Button::new("Add").variant(ButtonVariant::Contrast).disabled(full).on_press(move |s: &mut Yono| s.answer_offer(&added, true)).build(k).label(format!("Add {}", o.word)).key(format!("take-{}", o.word))),
        )
    });
    let offers = (!s.offers.is_empty()).then(|| col().w_full().gap(8.0).child(heading(k, "From your corrections")).child(card(k, offers).key("offers")));
    let hint = if full {
        format!("That's {MOST_WORDS}, the most Yono can listen for. Delete one to add another.")
    } else {
        "Names and terms you say often. Yono listens for them while you speak.".into()
    };
    page("words", k,
        col()
            .w_full()
            .px(28.0)
            .pb(24.0)
            .gap(16.0)
            .child(text(hint).font(k.ty.body).color(k.c.text_muted).wrap())
            .children(offers)
            .child(card(k, std::iter::once(add).chain(rows)).key("my-words"))
            .child(card(k, [screen, learn])),
    )
}

// Replacements

fn replacements(s: &Yono, k: &Kit) -> El {
    // The same width in every row, so that the arrows line up.
    let end = |control: El| row().w(52.0).shrink_by(0.0).justify_end().center_y().child(control);
    let ready = !s.new_from.text.trim().is_empty() && !s.new_to.text.trim().is_empty();
    let add = row()
        .key("add-row")
        .w_full()
        .h(52.0)
        .gap(8.0)
        .center_y()
        .child(
            el().grow(1.0).child(
                TextInput::new(&s.new_from).label("Yono writes").placeholder("Yono writes").width(None).on_edit(|s: &mut Yono| &mut s.new_from).build(k).key("from"),
            ),
        )
        .child(icon(&glyphs::ARROW_RIGHT, 16.0).color(k.c.icon_muted))
        .child(
            el().grow(1.0).child(
                TextInput::new(&s.new_to)
                    .label("You want")
                    .placeholder("You want")
                    .width(None)
                    .on_edit(|s: &mut Yono| &mut s.new_to)
                    .on_submit(|s: &mut Yono, _: &mut Tx| s.add_replacement())
                    .build(k)
                    .key("to"),
            ),
        )
        .child(end(Button::new("Add").variant(ButtonVariant::Contrast).disabled(!ready).on_press(|s: &mut Yono| s.add_replacement()).build(k).key("add")));
    let rules = s.settings.replacements.iter().map(|rule| {
        let from = rule.from.clone();
        row()
            .key(format!("rule-{from}"))
            .w_full()
            .h(44.0)
            .gap(8.0)
            .center_y()
            .child(text(rule.from.clone()).font(k.ty.body).color(k.c.text_muted).truncate().grow(1.0))
            .child(icon(&glyphs::ARROW_RIGHT, 16.0).color(k.c.icon_faint))
            .child(text(rule.to.clone()).font(k.ty.body).color(k.c.text_base).truncate().grow(1.0))
            .child(end(
                IconButton::new(&TRASH)
                    .variant(IconButtonVariant::GhostDanger)
                    .label(format!("Delete {from}"))
                    .on_press(move |s: &mut Yono| s.change(|s| s.replacements.retain(|r| r.from != from)))
                    .build(k),
            ))
    });
    page("replacements", k,
        col()
            .w_full()
            .px(28.0)
            .pb(24.0)
            .gap(16.0)
            .child(text("When Yono still gets something wrong, have it write something else.").font(k.ty.body).color(k.c.text_muted).wrap())
            .child(card(k, std::iter::once(add).chain(rules)).key("rules")),
    )
}

// Apps

fn apps(s: &Yono, k: &Kit, layer: &mut Vec<El>) -> El {
    let rules = &s.settings.apps;
    let others: Vec<_> = s.open_apps.iter().filter(|(id, _)| s.settings.rule(id).is_none()).map(|(id, name)| SelectOption::new(id.clone(), name.clone())).collect();
    let add = Select::options(ADD_APP, others)
        .label("Add an app")
        .placeholder("Choose an app")
        .appearance(SelectAppearance::Field)
        .width(200.0)
        .open(s.menu.as_deref() == Some(ADD_APP))
        .on_toggle(|s: &mut Yono| {
            s.menu = if s.menu.as_deref() == Some(ADD_APP) { None } else { Some(ADD_APP.into()) };
            s.load_apps();
        })
        .on_close(|s: &mut Yono| s.menu = None)
        .on_choose(|s: &mut Yono, id: &str, _: &mut Tx| {
            s.add_app(id);
            s.menu = None;
        })
        .build(k, layer);
    let add = line(k, "Add an app", Some("Open it first if it isn't in the list."), add);
    let mut cards = Vec::new();
    for rule in rules {
        let (id, name) = (rule.id.clone(), &rule.name);
        let removed = id.clone();
        let title = row().key(format!("app-{id}")).w_full().h(44.0).gap(12.0).center_y().child(text(name.clone()).font(k.ty.ui_medium).color(k.c.text_base).truncate().grow(1.0)).child(
            IconButton::new(&TRASH)
                .variant(IconButtonVariant::GhostDanger)
                .label(format!("Delete {name}"))
                .on_press(move |s: &mut Yono| s.change(|s| s.apps.retain(|a| a.id != removed)))
                .build(k),
        );
        let (style, _, _, style_hint) = STYLES.iter().find(|(_, style, ..)| *style == rule.style).copied().unwrap_or(STYLES[0]);
        let styles = STYLES.iter().map(|&(id, _, name, _)| SelectOption::new(id, name)).collect();
        let of = id.clone();
        let style = menu(s, k, layer, format!("style-{id}"), &format!("Writing in {name}"), styles, style, move |s, chosen| {
            if let Some((_, style, ..)) = STYLES.iter().find(|(id, ..)| *id == chosen) {
                s.change_app(&of, |a| a.style = *style);
            }
        });
        let typing = rule.typing.and_then(|t| TYPING.iter().find(|(id, ..)| typing_of(id) == t)).map_or(AS_IN_SETTINGS, |(id, ..)| id);
        let typings = std::iter::once((AS_IN_SETTINGS, "As in Settings")).chain(TYPING.iter().map(|&(id, name, _)| (id, name)));
        let of = id.clone();
        let typing = menu(s, k, layer, format!("typing-{id}"), &format!("Text appears in {name}"), typings.map(|(id, name)| SelectOption::new(id, name)).collect(), typing, move |s, chosen| {
            let typing = (chosen != AS_IN_SETTINGS).then(|| typing_of(chosen));
            s.change_app(&of, |a| a.typing = typing);
        });
        cards.push(card(k, [title, line(k, "Writing", Some(style_hint), style), line(k, "Text appears", None, typing)]).key(format!("rule-{id}")));
    }
    page("apps", k,
        col()
            .w_full()
            .px(28.0)
            .pb(24.0)
            .gap(16.0)
            .child(text("Write differently in some apps, like without a full stop in a chat.").font(k.ty.body).color(k.c.text_muted).wrap())
            .child(card(k, [add]))
            .children(cards),
    )
}

// Settings

fn settings(s: &Yono, k: &Kit, layer: &mut Vec<El>) -> El {
    let owner = s.shortcut_owner.clone();
    let shortcut = ShortcutRecorder::new("shortcut", &s.recorder, |s: &mut Yono| &mut s.recorder)
        .label("Dictation shortcut")
        .on_change(|s: &mut Yono, next, _| s.change_shortcut(next))
        .error_message(move |error: &ShortcutError, chord: Option<&Shortcut>| match (chord, &owner) {
            (Some(chord), Some(owner)) => format!("{owner} already uses {}.", chord.keycaps().join(" ")),
            _ => shortcut_error_message(error, chord),
        })
        .width(200.0)
        .build(k);

    let default_name = s.devices.iter().find(|d| d.is_default).map_or_else(|| "System default".into(), |d| format!("System default ({})", d.name));
    let mut microphones = vec![SelectOption::new(DEFAULT_MICROPHONE, default_name)];
    microphones.extend(s.devices.iter().map(|d| SelectOption::new(d.id.clone(), d.name.clone())));
    if let Some(gone) = s.settings.microphone.as_ref().filter(|id| !s.devices.iter().any(|d| d.id == **id)) {
        microphones.push(SelectOption::new(gone.clone(), "Not connected"));
    }
    let microphone = menu(s, k, layer, "microphone", "Microphone", microphones, s.settings.microphone.as_deref().unwrap_or(DEFAULT_MICROPHONE), |s, id| {
        let id = (id != DEFAULT_MICROPHONE).then(|| id.to_owned());
        s.change(|s| s.microphone = id);
    });
    let (typing, _, typing_hint) = TYPING.iter().find(|(id, ..)| typing_of(id) == s.settings.typing).copied().unwrap_or(TYPING[0]);
    let typings = TYPING.iter().map(|&(id, name, _)| SelectOption::new(id, name)).collect();
    let typing = menu(s, k, layer, "typing", "Text appears", typings, typing, |s, id| {
        let typing = typing_of(id);
        s.change(|s| s.typing = typing);
    });
    let kept = KEEP.iter().find(|(.., days)| *days == s.settings.keep_days).map_or("7", |(id, ..)| id);
    let keeps = KEEP.iter().map(|&(id, name, _)| SelectOption::new(id, name)).collect();
    let keep = menu(s, k, layer, "keep", "Keep in History", keeps, kept, |s, id| {
        if let Some((.., days)) = KEEP.iter().find(|(k, ..)| *k == id) {
            s.change_keep_days(*days);
        }
    });
    let switch = |key: &'static str, label: &str, of: fn(&mut Settings) -> &mut bool| {
        let mut now = s.settings.clone();
        Switch::new(*of(&mut now))
            .label(label)
            .hide_label()
            .flat()
            .on_toggle(move |s: &mut Yono| {
                s.change(|s| {
                    let on = of(s);
                    *on = !*on;
                });
            })
            .build(k)
            .key(key)
    };
    let on = s.login.is_enabled();
    let login = Switch::new(on).label("Open at login").hide_label().flat().on_toggle(move |s: &mut Yono| s.change_login(!on)).build(k).key("login");
    let login_hint = match s.login {
        LoginItemStatus::RequiresApproval => "Approve Yono in System Settings, under Login Items.",
        _ => "Yono waits in the menu bar.",
    };

    let line = |title: &str, hint: Option<&str>, control: El| line(k, title, hint, control);
    let accurate = match s.fetching_large() {
        Some(f) => downloading(k, f, "More accurate").min_h(72.0),
        None => {
            let on = s.settings.accurate;
            let hint = if on {
                "English is written by a large model. Turning this off deletes it.".to_owned()
            } else {
                format!("About a third fewer mistakes in English. Downloads {} once.", size(&large::PACK))
            };
            let control = Switch::new(on).label("More accurate").hide_label().flat().on_toggle(|s: &mut Yono| s.change_accurate()).build(k).key(ACCURATE);
            let failed = s.fetch_failed.as_ref().filter(|(c, _)| *c == ACCURATE).map(|(_, why)| text(why.clone()).font(k.ty.small).color(k.c.danger.fg).wrap().pb(12.0));
            col().w_full().child(line("More accurate", Some(&hint), control)).children(failed)
        }
    };
    let dictation = [
        line("Shortcut", Some("Hold while you speak, or tap to start and stop."), shortcut),
        line("Microphone", None, microphone),
        line("Text appears", Some(typing_hint), typing),
        accurate,
        line("Sounds", Some("When Yono starts and stops listening."), switch("sounds", "Sounds", |s| &mut s.sounds)),
    ];
    let writing = [
        line("Leave out \u{201c}um\u{201d} and \u{201c}uh\u{201d}", Some("And words said twice by accident, like \u{201c}the the\u{201d}."), switch("fillers", "Leave out um and uh", |s| &mut s.drop_fillers)),
        line(
            "Spoken commands",
            Some("Say one on its own, with a short pause before and after."),
            switch("line-breaks", "Spoken commands", |s| &mut s.line_breaks),
        ),
        line(
            "Fit into the sentence",
            Some("In the middle of one, no capital letter at the start and no full stop at the end."),
            switch("fit", "Fit into the sentence", |s| &mut s.fit),
        ),
        line("End with a space", Some("Ready for the next sentence."), switch("trailing-space", "End with a space", |s| &mut s.trailing_space)),
    ];
    let commands = s.settings.line_breaks.then(|| {
        let command = |&(say, does): &(&str, &str)| {
            row()
                .w_full()
                .min_h(36.0)
                .py(6.0)
                .gap(16.0)
                .center_y()
                .child(text(format!("\u{201c}{say}\u{201d}")).font(k.ty.body).color(k.c.text_base).w(144.0).shrink_by(0.0))
                .child(text(does).font(k.ty.body).color(k.c.text_muted).wrap().grow(1.0).min_w(0.0))
        };
        col().w_full().gap(8.0).child(heading(k, "What you can say")).child(card(k, COMMANDS.iter().map(command)).key("commands"))
    });
    let general = [
        line("Keep in History", None, keep),
        line("Open at login", Some(login_hint), login),
        updates(s, k),
        line("Look for updates", Some("Once a day, Yono asks GitHub which one is the newest."), switch("updates", "Look for updates", |s| &mut s.updates)),
    ];
    let group = |title: &str, lines: Vec<El>| col().w_full().gap(8.0).child(heading(k, title)).child(card(k, lines));
    let list = col()
        .w_full()
        .px(28.0)
        .pb(24.0)
        .gap(24.0)
        .child(group("Dictation", dictation.into()))
        .child(group("Writing", writing.into()))
        .children(commands)
        .child(group("Yono", general.into()));
    let footer = text("Speech is turned into text on this Mac and never leaves it.");
    page("settings", k, list.child(footer.font(k.ty.small).color(k.c.text_muted).wrap()))
}

/// This version, and the way to the next one.
fn updates(s: &Yono, k: &Kit) -> El {
    let look = || Button::new("Look Now").variant(ButtonVariant::Ghost).on_press(|s: &mut Yono| s.look_for_update(true)).build(k).key("look-for-update");
    let (hint, control) = match &s.update {
        Update::Unknown => (None, look()),
        Update::Looking => (Some("Looking for a new version\u{2026}".to_owned()), el()),
        Update::Newest => (Some("This is the newest version.".into()), look()),
        Update::Found(release) => (
            Some(format!("Version {} is there. {:.0} MB.", release.version, release.megabytes())),
            Button::new("Update").variant(ButtonVariant::Contrast).on_press(|s: &mut Yono| s.get_update()).build(k).key("get-update"),
        ),
        Update::Fetching { release, part, .. } => {
            let stop = Button::new("Cancel").variant(ButtonVariant::Ghost).on_press(|s: &mut Yono| s.stop_update()).build(k).key("stop-update");
            return progress(k, &format!("Downloading {}", release.version), *part, release.megabytes(), stop).min_h(56.0);
        }
        Update::Installing | Update::Installed(_) => (Some("Yono will open again in a moment.".into()), el()),
        Update::Failed(why) => (Some(why.clone()), look()),
    };
    line(k, &format!("Yono {MINE}"), hint.as_deref(), control)
}

/// A setting: what it is on the left, and its control on the right.
fn line(k: &Kit, title: &str, hint: Option<&str>, control: El) -> El {
    row()
        .w_full()
        .min_h(56.0)
        .py(8.0)
        .gap(24.0)
        .center_y()
        .justify_between()
        .child(
            col()
                .grow(1.0)
                .gap(2.0)
                .min_w(0.0)
                .child(text(title.to_owned()).font(k.ty.ui_medium).color(k.c.text_base))
                .children(hint.map(|h| text(h.to_owned()).font(k.ty.small).color(k.c.text_muted).wrap())),
        )
        .child(control)
}

#[allow(clippy::too_many_arguments)]
fn menu(
    s: &Yono,
    k: &Kit,
    layer: &mut Vec<El>,
    key: impl Into<String>,
    label: &str,
    options: Vec<SelectOption>,
    current: &str,
    choose: impl Fn(&mut Yono, &str) + Clone + 'static,
) -> El {
    let key: String = key.into();
    let open = s.menu.as_ref() == Some(&key);
    let toggled = key.clone();
    Select::options(key, options)
        .label(label)
        .appearance(SelectAppearance::Field)
        .width(200.0)
        .current(Some(current))
        .open(open)
        .on_toggle(move |s: &mut Yono| s.menu = if s.menu.as_ref() == Some(&toggled) { None } else { Some(toggled.clone()) })
        .on_close(|s: &mut Yono| s.menu = None)
        .on_choose(move |s: &mut Yono, id: &str, _: &mut Tx| {
            choose(s, id);
            s.menu = None;
        })
        .build(k, layer)
}

