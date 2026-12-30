//! Which language is in which speech model, and fetching the models that don't ship with Yono.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::large;
use crate::macos::Sha1;
use crate::update;

/// The large model, as its authors' weights were converted for transcribe.cpp.
const LARGE: &str = "https://huggingface.co/handy-computer/parakeet-unified-en-0.6b-gguf/resolve/843b1b175ace04f5a89d379c79e2518c0d065b25";
/// tinyasr's models, at the commit `vendor/tinyasr` was copied from.
const SOURCE: &str = "https://raw.githubusercontent.com/dkaraush/tinyasr/c2e03f26442ab2e4b9e14c3919a85eede2f86d84/models";

pub struct Pack {
    pub name: &'static str,
    pub bytes: u64,
    /// The file's id in git, which is a checksum of it.
    pub blob: &'static str,
    /// Codes as the model names them, and what to call them.
    pub languages: &'static [(&'static str, &'static str)],
}

/// The first one is built into the app.
pub static PACKS: &[Pack] = &[
    Pack {
        name: "en-ru-uk",
        bytes: 33_400_935,
        blob: "b3c9fc7d8f0270eaeae847dfb85d43e81450308f",
        languages: &[("en", "English"), ("ru", "Russian"), ("uk", "Ukrainian")],
    },
    Pack {
        name: "en-es-it-pt",
        bytes: 32_201_841,
        blob: "fa7fd4dd5521159511303a93b307cef17dfbd7b7",
        languages: &[("es", "Spanish"), ("it", "Italian"), ("pt", "Portuguese")],
    },
    Pack {
        name: "fr-de",
        bytes: 32_274_593,
        blob: "12ade73014b8d33d2b7b12fa23b8e8fd5e9180e0",
        languages: &[("fr", "French"), ("de", "German")],
    },
    Pack {
        name: "ar",
        bytes: 31_288_207,
        blob: "e5b5af55e1ffcb6a8810ac80c3f84070c519e02d",
        languages: &[("ar", "Arabic"), ("ar-EG", "Arabic (Egypt)"), ("ar-Levantine", "Arabic (Levant)"), ("ar-Gulf", "Arabic (Gulf)"), ("ar-IQ", "Arabic (Iraq)"), ("ar-MA", "Arabic (Morocco)"), ("ar-DZ", "Arabic (Algeria)"), ("ar-TN", "Arabic (Tunisia)"), ("ar-LY", "Arabic (Libya)"), ("ar-SD", "Arabic (Sudan)"), ("ar-YE", "Arabic (Yemen)"), ("ar-MR", "Arabic (Mauritania)")],
    },
    Pack {
        name: "zh",
        bytes: 37_248_441,
        blob: "ba43ae0609a817720c61a403bf7f7dd3039740b4",
        languages: &[("zh-Hans", "Chinese (Simplified)"), ("zh-Hant", "Chinese (Traditional)")],
    },
    Pack {
        name: "yue",
        bytes: 39_728_127,
        blob: "072482a3ba57013df0d1028769ff7af8dfa1e42d",
        languages: &[("yue", "Cantonese")],
    },
    Pack {
        name: "ja",
        bytes: 38_764_152,
        blob: "72c82e4d2acc91d8a00adabec8f50d2e7c1266e4",
        languages: &[("ja", "Japanese")],
    },
    Pack {
        name: "ko",
        bytes: 37_771_646,
        blob: "f9bdfb76ffc02fc10a2ae16b1b759f62f5679b08",
        languages: &[("ko", "Korean")],
    },
    Pack {
        name: "vi",
        bytes: 36_794_081,
        blob: "eeb9ddeb0ea627bf6e808eb1381d3c5a2d6fd790",
        languages: &[("vi", "Vietnamese")],
    },
    Pack {
        name: "th-lo",
        bytes: 36_804_890,
        blob: "63c26a1290c918b402e7cb198f3a9e934bc73ff5",
        languages: &[("th", "Thai"), ("lo", "Lao")],
    },
    Pack {
        name: "hi-mr-ur",
        bytes: 31_845_599,
        blob: "27176a4e7ca0cb5f1b4fe709a5c60c257c372aeb",
        languages: &[("hi", "Hindi"), ("mr", "Marathi"), ("ur", "Urdu")],
    },
    Pack {
        name: "bn",
        bytes: 35_834_382,
        blob: "ee34ebaeaf5d2688142e9a1fb9daab21744f19a0",
        languages: &[("bn", "Bengali")],
    },
    Pack {
        name: "gu-bn-pa-si-or-as",
        bytes: 38_290_793,
        blob: "55dd275c1bdfaf5ed1d01f5681bac8d145a0c1f2",
        languages: &[("gu", "Gujarati"), ("pa", "Punjabi"), ("si", "Sinhala"), ("or", "Odia"), ("as", "Assamese")],
    },
    Pack {
        name: "ta-te-kn-ml",
        bytes: 38_749_394,
        blob: "023013fca051f4992c716fc187a42eb3ffd15deb",
        languages: &[("ta", "Tamil"), ("te", "Telugu"), ("kn", "Kannada"), ("ml", "Malayalam")],
    },
    Pack {
        name: "id-ms",
        bytes: 31_307_751,
        blob: "e62b09365ba24bfeb475a8704dd6c37104669bf6",
        languages: &[("id", "Indonesian"), ("ms", "Malay")],
    },
    Pack {
        name: "my",
        bytes: 35_838_550,
        blob: "43675ed1906ef782fd3e6638925d9512b7a50d9a",
        languages: &[("my", "Burmese")],
    },
    Pack {
        name: "en-km",
        bytes: 30_127_841,
        blob: "d27d2c9df9ecf6fdb60a7a4f5a08e22a402c2264",
        languages: &[("km", "Khmer")],
    },
    Pack {
        name: "tr-az",
        bytes: 31_313_514,
        blob: "1aaa2c366bd33dc6d269f126d5704a2b4aecc2c7",
        languages: &[("tr", "Turkish"), ("az", "Azerbaijani")],
    },
    Pack {
        name: "fa",
        bytes: 35_815_700,
        blob: "548616f1c77cf1bc24e23b851b1d4f83310f2871",
        languages: &[("fa", "Persian")],
    },
    Pack {
        name: "he",
        bytes: 37_799_563,
        blob: "31950e1a4d12af7f8964f91aefaf7d0b8449eb45",
        languages: &[("he", "Hebrew")],
    },
    Pack {
        name: "ku",
        bytes: 36_787_172,
        blob: "de6b8d4792a4e1aaaba0ccf8cc228ff0fa72f65a",
        languages: &[("ku-Kurmanji", "Kurdish (Kurmanji)"), ("ku-Sorani", "Kurdish (Sorani)")],
    },
    Pack {
        name: "nl-sv-no-da-is-af",
        bytes: 38_278_216,
        blob: "3899856af968762647f00c6d296a93497e87b93b",
        languages: &[("nl", "Dutch"), ("sv", "Swedish"), ("no-Bokmål", "Norwegian (Bokmål)"), ("no-Nynorsk", "Norwegian (Nynorsk)"), ("da", "Danish"), ("is", "Icelandic"), ("af", "Afrikaans")],
    },
    Pack {
        name: "pl-cs-sk",
        bytes: 31_813_790,
        blob: "793fdfaa21522e330f0e2d62b8bd8154be4d40df",
        languages: &[("pl", "Polish"), ("cs", "Czech"), ("sk", "Slovak")],
    },
    Pack {
        name: "hu-fi-et",
        bytes: 37_774_766,
        blob: "06470ed242f8447ce4fbd9ff5474ab6a1bc18161",
        languages: &[("hu", "Hungarian"), ("fi", "Finnish"), ("et", "Estonian")],
    },
    Pack {
        name: "ro-sq",
        bytes: 36_809_390,
        blob: "46092b338d97dc2892daa5025f33ea5ce5cccf6c",
        languages: &[("ro", "Romanian"), ("sq", "Albanian")],
    },
    Pack {
        name: "el",
        bytes: 35_845_004,
        blob: "5818dac493899ecc51719473660717419e3ff072",
        languages: &[("el", "Greek")],
    },
    Pack {
        name: "bg-sr-hr-bs-sl-mk",
        bytes: 36_792_926,
        blob: "b9ac452fb4267758da0232cb4420d6fa2fa7e804",
        languages: &[("bg", "Bulgarian"), ("sr", "Serbian (Cyrillic)"), ("sr_latn", "Serbian (Latin)"), ("hr", "Croatian"), ("bs", "Bosnian"), ("sl", "Slovenian"), ("mk", "Macedonian")],
    },
    Pack {
        name: "lt-lv",
        bytes: 36_807_639,
        blob: "86b59bf69fd4cba0d93dbf651f8c6f20320f57d8",
        languages: &[("lt", "Lithuanian"), ("lv", "Latvian")],
    },
    Pack {
        name: "be",
        bytes: 36_771_925,
        blob: "4511fad2161cfce94c09f848f9a7ce9930f0c2af",
        languages: &[("be", "Belarusian")],
    },
    Pack {
        name: "ka-hy",
        bytes: 36_813_389,
        blob: "912d07579523bce90740b97f6c34507873ecd3dd",
        languages: &[("ka", "Georgian"), ("hy", "Armenian")],
    },
    Pack {
        name: "kk-ky",
        bytes: 37_766_871,
        blob: "2c7ee4f5d434a94861f4b47bc2fa406a59605ee1",
        languages: &[("kk", "Kazakh"), ("ky", "Kyrgyz")],
    },
    Pack {
        name: "uz",
        bytes: 34_192_850,
        blob: "c401f86636f691edb358866ac1deafed68cc812f",
        languages: &[("uz-Latn", "Uzbek (Latin)"), ("uz-Cyrl", "Uzbek (Cyrillic)")],
    },
    Pack {
        name: "tg",
        bytes: 36_742_404,
        blob: "4890e8659d226ac50c34392eb592f522c1387aa7",
        languages: &[("tg", "Tajik")],
    },
    Pack {
        name: "tk",
        bytes: 36_778_359,
        blob: "4747052681da3087fc354083ac8924fad98e2e24",
        languages: &[("tk", "Turkmen")],
    },
    Pack {
        name: "tt-ba",
        bytes: 37_754_690,
        blob: "a1416247f9cfb009222f5ae4fe6ee2463b132fdb",
        languages: &[("tt", "Tatar"), ("ba", "Bashkir")],
    },
    Pack {
        name: "mn",
        bytes: 36_715_471,
        blob: "a41a44c3da359041fa0ba9e0a9220cd4bd11a799",
        languages: &[("mn", "Mongolian")],
    },
    Pack {
        name: "am",
        bytes: 36_730_123,
        blob: "16a7dd25be899759c681947841406842d7687f32",
        languages: &[("am", "Amharic")],
    },
];

pub fn bundled(pack: &Pack) -> bool {
    pack.name == PACKS[0].name
}

fn file(pack: &Pack) -> String {
    format!("{}.{}", pack.name, if pack.name == large::PACK.name { "gguf" } else { "tzf.gz" })
}

fn url(pack: &Pack) -> String {
    format!("{}/{}", if pack.name == large::PACK.name { LARGE } else { SOURCE }, file(pack))
}

/// The pack that has `code`.
pub fn of(code: &str) -> Option<&'static Pack> {
    PACKS.iter().find(|p| p.languages.iter().any(|(c, _)| *c == code))
}

pub fn name_of(code: &str) -> &str {
    PACKS.iter().flat_map(|p| p.languages).find(|(c, _)| *c == code).map_or(code, |(_, name)| name)
}

/// Every language, by name.
pub fn languages() -> Vec<(&'static str, &'static str)> {
    let mut all: Vec<_> = PACKS.iter().flat_map(|p| p.languages).copied().collect();
    all.sort_by_key(|(_, name)| *name);
    all
}

/// Where downloaded packs live.
#[derive(Clone, Debug)]
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn path(&self, pack: &Pack) -> PathBuf {
        self.0.join(file(pack))
    }
    pub fn has(&self, pack: &Pack) -> bool {
        bundled(pack) || self.path(pack).is_file()
    }
    /// Removes what a download left behind when Yono quit during it.
    pub fn tidy(&self) {
        for file in std::fs::read_dir(&self.0).into_iter().flatten().flatten() {
            if file.path().extension().is_some_and(|e| e.to_string_lossy().starts_with("part")) {
                std::fs::remove_file(file.path()).ok();
            }
        }
    }
    pub fn remove(&self, pack: &Pack) {
        std::fs::remove_file(self.path(pack)).ok();
    }
}

/// A download under way. Dropping it stops the download.
pub struct Download {
    curl: Arc<Mutex<Curl>>,
}

#[derive(Default)]
struct Curl {
    child: Option<Child>,
    /// Maybe before it began.
    stopped: bool,
}

impl Drop for Download {
    fn drop(&mut self) {
        let mut curl = self.curl.lock().unwrap_or_else(PoisonError::into_inner);
        curl.stopped = true;
        if let Some(child) = curl.child.as_mut() {
            child.kill().ok();
        }
    }
}

impl Download {
    /// For a picture of one.
    pub fn sample() -> Self {
        Self { curl: Arc::default() }
    }
}

/// A file to download.
pub struct Source {
    pub url: String,
    pub bytes: u64,
    /// Its id in git, which is a checksum of it.
    pub blob: String,
}

impl From<&Pack> for Source {
    fn from(pack: &Pack) -> Self {
        Self { url: url(pack), bytes: pack.bytes, blob: pack.blob.into() }
    }
}

/// Fetches `source` with the system's `curl` and saves it as `target`. `progress` gets 0 to 1. `done` runs once, with an
/// error when the download was stopped.
pub fn download(target: PathBuf, source: Source, progress: impl Fn(f32) + Send + 'static, done: impl FnOnce(Result<(), String>) + Send + 'static) -> Download {
    let curl: Arc<Mutex<Curl>> = Arc::default();
    let slot = curl.clone();
    std::thread::spawn(move || {
        // Its own name: a stopped download may still be tidying up when the next one starts.
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let part = target.with_extension(format!("part{}", COUNT.fetch_add(1, Ordering::Relaxed)));
        let result = fetch(&source, &part, &slot, progress).and_then(|()| std::fs::rename(&part, &target).map_err(|e| format!("Couldn't save it: {e}.")));
        if result.is_err() {
            std::fs::remove_file(&part).ok();
        }
        done(result);
    });
    Download { curl }
}

fn fetch(source: &Source, part: &Path, slot: &Mutex<Curl>, progress: impl Fn(f32)) -> Result<(), String> {
    let unsaved = |e: std::io::Error| format!("Couldn't save it: {e}.");
    if let Some(dir) = part.parent() {
        std::fs::create_dir_all(dir).map_err(unsaved)?;
    }
    let mut out = std::fs::File::create(part).map_err(unsaved)?;
    // Through a pipe, so that curl ends with Yono.
    let mut child = Command::new("/usr/bin/curl")
        .args(["--fail", "--silent", "--location", "--proto", update::protocols(), "--proto-redir", update::protocols(), "--connect-timeout", "15"])
        // No byte for a minute: the connection is gone.
        .args(["--speed-limit", "1", "--speed-time", "60"])
        .arg(&source.url)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Couldn't start the download: {e}."))?;
    let mut download = child.stdout.take().ok_or("Couldn't start the download.")?;
    {
        let mut curl = slot.lock().unwrap_or_else(PoisonError::into_inner);
        if curl.stopped {
            child.kill().ok();
        }
        curl.child = Some(child);
    }
    let (mut sum, mut got, mut told) = (git_blob(source.bytes), 0, Instant::now());
    let mut buffer = vec![0; 1 << 16];
    let saved = loop {
        match download.read(&mut buffer) {
            Ok(0) | Err(_) => break Ok(()),
            Ok(n) => {
                if let Err(e) = out.write_all(&buffer[..n]) {
                    break Err(unsaved(e));
                }
                sum.add(&buffer[..n]);
                got += n as u64;
            }
        }
        if told.elapsed() > Duration::from_millis(120) {
            told = Instant::now();
            progress((got as f32 / source.bytes as f32).min(1.0));
        }
    };
    // Closed before waiting for curl, which otherwise waits for us when the disk is full.
    drop(download);
    let status = slot.lock().unwrap_or_else(PoisonError::into_inner).child.as_mut().map(Child::wait);
    saved?;
    if !matches!(status, Some(Ok(status)) if status.success()) {
        return Err("The download failed. Check your connection and try again.".into());
    }
    if sum.hex() == source.blob { Ok(()) } else { Err("The download was damaged. Try again.".into()) }
}

/// Git's checksum of a file of `bytes`, before its content.
fn git_blob(bytes: u64) -> Sha1 {
    let mut sum = Sha1::new();
    sum.add(format!("blob {bytes}\0").as_bytes());
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_is_listed_once() {
        let all = languages();
        for pair in all.windows(2) {
            assert!(pair[0].1 < pair[1].1, "{pair:?}");
        }
        let mut codes: Vec<_> = all.iter().map(|(code, _)| code).collect();
        codes.sort();
        codes.dedup();
        assert_eq!(codes.len(), all.len());
        assert_eq!(name_of("fr"), "French");
        assert_eq!(of("de").unwrap().name, "fr-de");
        assert!(of("xx").is_none());
    }

    #[test]
    fn checksums_match_git() {
        let of = |bytes: &[u8]| {
            let mut sum = git_blob(bytes.len() as u64);
            bytes.chunks(1000).for_each(|part| sum.add(part));
            sum.hex()
        };
        assert_eq!(of(b"hello\n"), "ce013625030ba8dba906f756967f9e9ca394464a");
        assert_eq!(of(include_bytes!("../assets/models/en-ru-uk.tzf.gz")), PACKS[0].blob);
    }
}
