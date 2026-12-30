//! New versions of Yono, from its releases on GitHub. A new version replaces this one only when it is signed with the
//! same key, so it takes more than a changed file on the way to get in.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use serde::Deserialize;

use crate::packs::{Download, Source};

const RELEASES: &str = "https://github.com/elmissouri16/yono/releases";
pub const MINE: &str = env!("CARGO_PKG_VERSION");
/// The folder beside the app where the new one is unpacked. On the same disk, so that swapping the two takes no time.
const BENCH: &str = ".yono-update";

/// What `release.sh` says about the newest version.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Release {
    pub version: String,
    bytes: u64,
    /// Of `Yono.zip`, as `git hash-object` gives it.
    blob: String,
}

#[derive(Default)]
pub enum Update {
    /// Not looked yet.
    #[default]
    Unknown,
    Looking,
    Newest,
    Found(Release),
    Fetching { id: u64, release: Release, part: f32, _download: Download },
    Installing,
    /// In place. It starts once nothing is being dictated.
    Installed(PathBuf),
    Failed(String),
}

impl Update {
    /// The version there is to get.
    pub fn found(&self) -> Option<&str> {
        if let Self::Found(release) = self { Some(&release.version) } else { None }
    }
    pub fn is_busy(&self) -> bool {
        matches!(self, Self::Looking | Self::Fetching { .. } | Self::Installing | Self::Installed(_))
    }
}

impl Release {
    /// For `--scene`.
    pub fn sample() -> Self {
        Self { version: "1.2.0".into(), bytes: 40_000_000, blob: String::new() }
    }
    pub fn megabytes(&self) -> f32 {
        self.bytes as f32 / 1e6
    }
    pub fn source(&self) -> Source {
        let folder = elsewhere().unwrap_or_else(|| format!("{RELEASES}/download/v{}", self.version));
        Source { url: format!("{folder}/Yono.zip"), bytes: self.bytes, blob: self.blob.clone() }
    }
}

/// `YONO_UPDATES`: another place to look, for check.sh. What is there still has to be signed.
fn elsewhere() -> Option<String> {
    std::env::var("YONO_UPDATES").ok()
}

/// The protocols for curl.
pub fn protocols() -> &'static str {
    if elsewhere().is_some() { "=https,http,file" } else { "=https" }
}

/// The newest version, if it is newer than this one.
pub fn look() -> Result<Option<Release>, String> {
    let folder = elsewhere().unwrap_or_else(|| format!("{RELEASES}/latest/download"));
    let answer = Command::new("/usr/bin/curl")
        .args(["--fail", "--silent", "--location", "--proto", protocols(), "--proto-redir", protocols(), "--max-time", "20", "--max-filesize", "10000"])
        .arg(format!("{folder}/update.json"))
        .stdin(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .ok_or("Couldn't look for a new version. Check your connection and try again.")?;
    let release: Release = serde_json::from_slice(&answer.stdout).map_err(|_| "Couldn't read what the newest version is.")?;
    Ok(is_newer(&release.version, MINE).then_some(release))
}

/// "0.10.0" is newer than "0.9.1". Anything but numbers is not.
fn is_newer(version: &str, than: &str) -> bool {
    let numbers = |v: &str| v.split('.').map(|n| n.parse().ok()).collect::<Option<Vec<u32>>>().filter(|n| n.len() == 3);
    matches!((numbers(version), numbers(than)), (Some(a), Some(b)) if a > b)
}

/// The app that is running.
pub fn my_app() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| format!("Yono can't find itself: {e}."))?;
    let app = exe.ancestors().nth(3).filter(|a| a.extension().is_some_and(|e| e == "app")).ok_or("This Yono isn't an app, so it can't update itself.")?;
    // macOS runs an app from a read-only place until it is moved.
    if app.starts_with("/Volumes") || app.components().any(|c| c.as_os_str() == "AppTranslocation") {
        return Err("Move Yono to Applications first, and open it there.".into());
    }
    Ok(app.to_owned())
}

/// Puts the app in `zip` where `app` is.
pub fn install(zip: &Path, app: &Path, release: &Release) -> Result<(), String> {
    let bench = app.parent().ok_or("Yono has no folder.")?.join(BENCH);
    std::fs::remove_dir_all(&bench).ok();
    let done = swap(zip, app, release, &bench);
    if done.is_err() {
        std::fs::remove_dir_all(&bench).ok();
    }
    std::fs::remove_file(zip).ok();
    done
}

fn swap(zip: &Path, app: &Path, release: &Release, bench: &Path) -> Result<(), String> {
    let refused = |e: std::io::Error| format!("macOS didn't let Yono replace itself: {e}.");
    std::fs::create_dir(bench).map_err(refused)?;
    if !Command::new("/usr/bin/ditto").args(["-x", "-k"]).args([zip, bench]).stdin(Stdio::null()).status().is_ok_and(|s| s.success()) {
        return Err("Couldn't unpack the new version.".into());
    }
    let (new, old) = (bench.join("Yono.app"), bench.join("old.app"));
    if !is_signed_like(app, &new) {
        return Err("The new version isn't signed by Yono's maker, so it was not installed.".into());
    }
    // An old version is signed too.
    if version_of(&new).as_deref() != Some(&release.version) {
        return Err("The download isn't the version it says. Try again later.".into());
    }
    std::fs::rename(app, &old).map_err(refused)?;
    std::fs::rename(&new, app).map_err(|e| {
        std::fs::rename(&old, app).ok();
        refused(e)
    })
}

/// Whether macOS would take `new` for `app`, as it does for its permissions.
fn is_signed_like(app: &Path, new: &Path) -> bool {
    let Ok(shown) = Command::new("/usr/bin/codesign").args(["-d", "-r-"]).arg(app).stdin(Stdio::null()).output() else { return false };
    let shown = String::from_utf8_lossy(&shown.stdout).into_owned();
    let Some(rule) = shown.lines().find_map(|l| l.trim_start_matches("# ").strip_prefix("designated => ")) else { return false };
    let check = Command::new("/usr/bin/codesign").args(["--verify", "--strict", "--deep"]).arg(format!("-R={rule}")).arg(new).stdin(Stdio::null()).output();
    check.is_ok_and(|o| o.status.success())
}

fn version_of(app: &Path) -> Option<String> {
    let plist = app.join("Contents/Info.plist");
    let said = Command::new("/usr/libexec/PlistBuddy").args(["-c", "Print :CFBundleShortVersionString"]).arg(plist).stdin(Stdio::null()).output().ok()?;
    Some(String::from_utf8(said.stdout).ok()?.trim().to_owned())
}

/// Opens `app` as soon as this process has ended, and clears away the old one.
pub fn open_after_me(app: &Path) {
    use std::os::unix::process::CommandExt;
    let bench = app.parent().unwrap_or(app).join(BENCH);
    let script = r#"while kill -0 "$1" 2>/dev/null; do sleep 0.1; done; open "$2"; rm -rf "$3""#;
    Command::new("/bin/sh")
        .args(["-c", script, "yono-update"])
        .arg(std::process::id().to_string())
        .args([app, &bench])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .inspect_err(|e| eprintln!("yono: the new version has to be opened by hand: {e}"))
        .ok();
}

/// Calls `ask` now and then: soon after the start, and every hour.
pub fn remind(ask: impl Fn() + Send + 'static) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(15));
        loop {
            ask();
            std::thread::sleep(Duration::from_secs(3600));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_go_by_number() {
        for (new, old, newer) in [("0.10.0", "0.9.1", true), ("1.0.0", "0.99.99", true), ("0.9.1", "0.9.1", false), ("0.9.0", "0.9.1", false), ("0.9", "0.8.1", false), ("../1", "0.8.1", false), ("", "0.8.1", false)] {
            assert_eq!(is_newer(new, old), newer, "{new} {old}");
        }
        assert!(is_newer("999.0.0", MINE));
    }

    /// Two apps signed on the spot, as far as that goes without a key: macOS takes only the very same one for it.
    #[test]
    fn only_a_version_signed_alike_gets_in() {
        let dir = std::env::temp_dir().join(format!("yono-update-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let make = |place: &str, version: &str| {
            let app = dir.join(place).join("Yono.app");
            std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
            std::fs::copy("/bin/echo", app.join("Contents/MacOS/yono")).unwrap();
            let plist = format!(
                r#"<?xml version="1.0"?><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>app.yono.Test</string><key>CFBundleExecutable</key><string>yono</string><key>CFBundlePackageType</key><string>APPL</string><key>CFBundleShortVersionString</key><string>{version}</string></dict></plist>"#
            );
            std::fs::write(app.join("Contents/Info.plist"), plist).unwrap();
            assert!(Command::new("/usr/bin/codesign").args(["--force", "--sign", "-"]).arg(&app).output().unwrap().status.success());
            app
        };
        let zip = |app: &Path| {
            let zip = dir.join("Yono.zip");
            assert!(Command::new("/usr/bin/ditto").args(["-c", "-k", "--keepParent"]).args([app, &zip]).status().unwrap().success());
            zip
        };
        let release = |version: &str| Release { version: version.into(), ..Release::sample() };
        let mine = make("mine", "1.0.0");
        let clean = || std::fs::read_dir(dir.join("mine")).unwrap().count() == 1 && version_of(&mine).as_deref() == Some("1.0.0");

        let other = zip(&make("other", "2.0.0"));
        assert!(install(&other, &mine, &release("2.0.0")).unwrap_err().contains("signed"));
        assert!(clean());
        std::fs::write(dir.join("Yono.zip"), "no zip").unwrap();
        assert!(install(&dir.join("Yono.zip"), &mine, &release("2.0.0")).unwrap_err().contains("unpack"));
        assert!(clean());
        // The same one again is let in, and only as the version it is.
        assert!(install(&zip(&mine), &mine, &release("2.0.0")).unwrap_err().contains("version"));
        assert!(clean());
        install(&zip(&mine), &mine, &release("1.0.0")).unwrap();
        assert!(mine.join("Contents/MacOS/yono").exists() && dir.join("mine").join(BENCH).join("old.app").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
