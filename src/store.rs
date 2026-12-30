//! Settings and history on disk. One thread does the writing, so the UI never waits for it and
//! the newest state always lands last.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::packs::{self, Folder};
use crate::text::{Replacement, Style};

/// `Settings::language` when Yono tells the language by itself.
pub const AUTOMATIC: &str = "auto";

pub const DAY: u64 = 24 * 60 * 60;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub shortcut: String,
    /// None: the system's default microphone.
    pub microphone: Option<String>,
    /// The one to write in, or `AUTOMATIC`.
    pub language: String,
    /// The user's languages. Automatic chooses among them.
    pub languages: Vec<String>,
    pub typing: Typing,
    /// Write English with the large model, which is downloaded for it.
    pub accurate: bool,
    /// How 0.2 said `BySentence`.
    #[serde(skip_serializing)]
    pub type_live: bool,
    pub drop_fillers: bool,
    /// "New line" and "new paragraph" make one, and "scratch that" deletes the last sentence.
    pub line_breaks: bool,
    pub sounds: bool,
    pub trailing_space: bool,
    /// Begin and end the way the text around the cursor needs.
    pub fit: bool,
    /// Days a dictation stays in History. None keeps them; Some(0) saves none.
    pub keep_days: Option<u64>,
    /// Names and terms to listen for, newest first, written the way the user does.
    pub words: Vec<String>,
    /// Also listen for the names in the window in front.
    pub screen_names: bool,
    pub replacements: Vec<Replacement>,
    /// Offer names for `words` that the user puts right after a dictation.
    pub learn: bool,
    /// Offered, and not wanted.
    pub unwanted: Vec<String>,
    /// Look for a new version of Yono once a day.
    pub updates: bool,
    /// When it last did, in Unix seconds.
    pub looked_for_update: u64,
    /// Where to write differently, newest first.
    pub apps: Vec<AppRule>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            shortcut: "alt+space".into(),
            microphone: None,
            language: "en".into(),
            languages: vec!["en".into()],
            typing: Typing::AtEnd,
            accurate: false,
            type_live: false,
            drop_fillers: true,
            line_breaks: true,
            sounds: false,
            trailing_space: true,
            fit: true,
            keep_days: Some(7),
            words: Vec::new(),
            screen_names: true,
            replacements: Vec::new(),
            learn: true,
            unwanted: Vec::new(),
            updates: true,
            looked_for_update: 0,
            apps: Vec::new(),
        }
    }
}

/// How to write in one app.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppRule {
    /// Its bundle identifier.
    pub id: String,
    pub name: String,
    pub style: Style,
    /// None: as in Settings.
    pub typing: Option<Typing>,
}

/// When text goes into the app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Typing {
    #[default]
    AtEnd,
    BySentence,
    ByWord,
    /// Every guess at once, before it is sure.
    Instant,
}

impl Settings {
    /// What the engine may write in: the chosen language, or all of the user's.
    pub fn spoken(&self) -> Vec<String> {
        if self.language == AUTOMATIC { self.languages.clone() } else { vec![self.language.clone()] }
    }

    pub fn rule(&self, app: &str) -> Option<&AppRule> {
        self.apps.iter().find(|a| a.id == app)
    }

    /// Puts right what an older version or an edited file left out: the language in use is one of
    /// the user's, and Automatic has a choice.
    pub fn repair(mut self) -> Self {
        if std::mem::take(&mut self.type_live) {
            self.typing = Typing::BySentence;
        }
        self.languages.retain(|code| packs::of(code).is_some());
        if self.language != AUTOMATIC && packs::of(&self.language).is_none() {
            self.language = "en".into();
        }
        if self.language != AUTOMATIC && !self.languages.contains(&self.language) {
            self.languages.push(self.language.clone());
        }
        if self.languages.is_empty() {
            self.languages.push("en".into());
        }
        if self.language == AUTOMATIC && self.languages.len() == 1 {
            self.language = self.languages[0].clone();
        }
        self
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: u64,
    /// Unix seconds.
    pub at: u64,
    pub text: String,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Drops entries older than `keep_days`. Newest first in, newest first out.
pub fn prune(history: &mut Vec<Entry>, keep_days: Option<u64>, now: u64) {
    if let Some(days) = keep_days {
        history.retain(|e| now.saturating_sub(e.at) < days * DAY);
    }
}

#[derive(Clone)]
pub struct Store {
    dir: PathBuf,
    writes: Sender<(PathBuf, Vec<u8>)>,
}

impl Store {
    /// `~/Library/Application Support/Yono`, or `YONO_DATA_DIR`.
    pub fn open() -> Self {
        let dir = std::env::var_os("YONO_DATA_DIR").map(PathBuf::from).unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Library/Application Support/Yono")
        });
        Self::at(dir)
    }

    pub fn at(dir: PathBuf) -> Self {
        let (writes, inbox) = channel::<(PathBuf, Vec<u8>)>();
        std::thread::spawn(move || {
            for (path, bytes) in inbox {
                if let Err(e) = write_private(&path, &bytes) {
                    eprintln!("yono: could not save {}: {e}", path.display());
                }
            }
        });
        Self { dir, writes }
    }

    /// None on the very first launch.
    pub fn settings(&self) -> Option<Settings> {
        read(&self.dir.join("settings.json")).map(Settings::repair)
    }
    /// Where a new version of Yono waits.
    pub fn update(&self) -> PathBuf {
        self.dir.join("Yono.zip")
    }
    pub fn models(&self) -> Folder {
        Folder(self.dir.join("models"))
    }
    pub fn history(&self) -> Vec<Entry> {
        read(&self.dir.join("history.json")).unwrap_or_default()
    }
    pub fn save_settings(&self, settings: &Settings) {
        self.write("settings.json", settings);
    }
    pub fn save_history(&self, history: &[Entry]) {
        self.write("history.json", history);
    }

    fn write<T: Serialize + ?Sized>(&self, name: &str, value: &T) {
        if let Ok(bytes) = serde_json::to_vec_pretty(value) {
            self.writes.send((self.dir.join(name), bytes)).ok();
        }
    }
}

/// None when the file is missing. One that can't be read is set aside, not overwritten.
fn read<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let bytes = std::fs::read(path).ok()?;
    match serde_json::from_slice(&bytes) {
        Ok(value) => Some(value),
        Err(e) => {
            eprintln!("yono: {} is damaged ({e}); kept as .bad", path.display());
            std::fs::rename(path, path.with_extension("json.bad")).ok();
            None
        }
    }
}

/// Readable only by this user, and never half written.
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let staged = path.with_extension("json.tmp");
    let mut file = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&staged)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    std::fs::rename(staged, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pruning_honours_the_setting() {
        let now = 100 * DAY;
        let entry = |id, days| Entry { id, at: now - days * DAY, text: String::new() };
        let all = vec![entry(3, 0), entry(2, 6), entry(1, 8)];
        for (keep, left) in [(Some(7), 2), (None, 3), (Some(0), 0), (Some(30), 3)] {
            let mut h = all.clone();
            prune(&mut h, keep, now);
            assert_eq!(h.len(), left, "{keep:?}");
        }
    }

    #[test]
    fn files_round_trip_privately_and_damage_is_set_aside() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("yono-store-{}", std::process::id()));
        let path = dir.join("settings.json");
        let settings = Settings { keep_days: None, ..Settings::default() };
        write_private(&path, &serde_json::to_vec(&settings).unwrap()).unwrap();
        assert_eq!(read::<Settings>(&path), Some(settings));
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);

        std::fs::write(&path, "{\"language\": \"ru\"}").unwrap();
        assert_eq!(read::<Settings>(&path).unwrap().shortcut, "alt+space", "missing fields take their defaults");

        std::fs::write(&path, "not json").unwrap();
        assert_eq!(read::<Settings>(&path), None);
        assert!(path.with_extension("json.bad").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn settings_from_an_older_version_get_a_language_list() {
        let old: Settings = serde_json::from_str(r#"{"language": "ru", "keep_days": 30}"#).unwrap();
        let new = old.repair();
        assert_eq!((new.language.as_str(), new.keep_days), ("ru", Some(30)));
        assert!(new.languages.contains(&"ru".to_owned()));
        let live: Settings = serde_json::from_str(r#"{"type_live": true}"#).unwrap();
        assert_eq!(live.repair().typing, Typing::BySentence);
        let alone = Settings { language: AUTOMATIC.into(), ..Settings::default() }.repair();
        assert_eq!(alone.language, "en");
        let odd = Settings { language: "xx".into(), languages: vec!["yy".into()], ..Settings::default() }.repair();
        assert_eq!((odd.language.as_str(), odd.languages), ("en", vec!["en".to_owned()]));
    }
}
