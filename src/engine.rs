//! tinyasr on its own thread: it transcribes a take when you stop, or sentence by sentence while
//! you speak. Models load when first needed, and the last two stay loaded. With "More accurate", English goes to the
//! large model instead, once that is loaded.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::Duration;

use crate::large::{self, Large, Live};
use crate::names::Names;
use crate::packs::{self, Folder, Pack};
use crate::screen::Seen;
use crate::store::Typing;
use crate::text;

pub const SAMPLE_RATE: u32 = tinyasr::SAMPLE_RATE;
const SECOND: usize = SAMPLE_RATE as usize;

/// Threads for one transcription. More than the fast cores of the smallest Apple chip only waits
/// on slow ones.
const THREADS: usize = 4;
/// Takes that are written at the end keep their first ten minutes. The others have no limit.
const LONGEST: usize = SECOND * 600;
/// Shorter takes hold no words.
const SHORTEST: usize = SECOND * 3 / 10;
/// Speech needed before guessing its language.
const TELLING: usize = SECOND * 2;
/// The most the language is guessed from at once.
const WINDOW: usize = SECOND * 30;
/// The user's own words, at most.
pub const MOST_WORDS: usize = 64;
/// How long finished speech waits for the screen to be read.
const READING: Duration = Duration::from_millis(300);
static BUNDLED: &[u8] = include_bytes!("../assets/models/en-ru-uk.tzf.gz");
pub static VAD: &[u8] = include_bytes!("../assets/models/silero_vad.onnx.gz");
static PARAGRAPHS: &[u8] = include_bytes!("../assets/models/tinypar.tpar.gz");
static LANGUAGE_ID: &[u8] = include_bytes!("../assets/models/tinylid.bin.gz");

/// What the microphone sends the engine. Dropping the sender without `Over` cancels.
pub enum Audio {
    Heard(Vec<f32>),
    Over,
}

pub struct Request {
    /// One language to write in, or several to choose from.
    pub languages: Vec<String>,
    /// What to report before the end.
    pub typing: Typing,
    /// Names and terms to listen for.
    pub words: Vec<String>,
    /// Brings what the window in front says, for the names in it.
    pub screen: Option<Receiver<Seen>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Progress {
    pub text: String,
    /// A finished sentence, after all earlier ones. Otherwise the words of the next one so far.
    pub finished: bool,
    pub language: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Heard {
    /// Empty when nobody spoke.
    pub text: String,
    /// The part of `text` not reported as finished.
    pub rest: String,
    pub language: String,
    /// The take was longer than what is written.
    pub cut: bool,
}

type Reply = Box<dyn FnOnce(Result<Heard, String>) + Send>;

struct Job {
    request: Request,
    audio: Receiver<Audio>,
    progress: Box<dyn Fn(Progress) + Send>,
    reply: Reply,
}

enum Order {
    Listen(Job),
    /// Load the large model from this file, or let go of it.
    Large(Option<PathBuf>, Told),
}

/// Called when loading failed.
type Told = Box<dyn FnOnce(String) + Send>;

#[derive(Clone)]
pub struct Engine {
    orders: Sender<Order>,
}

impl Engine {
    /// `first`: the language to have ready before the first key press.
    pub fn start(folder: Folder, first: String) -> Self {
        let (orders, inbox) = channel();
        std::thread::Builder::new()
            .name("yono-engine".into())
            .spawn(move || {
                crate::macos::raise_thread_priority();
                let mut models = Library::new(folder);
                models.get(&first).ok();
                for order in inbox {
                    match order {
                        Order::Listen(job) => {
                            if let Some(result) = listen(&mut models, &job).transpose() {
                                (job.reply)(result);
                            }
                        }
                        Order::Large(None, _) => models.large = Slot::Empty,
                        Order::Large(Some(file), failed) => models.load_large(file, failed),
                    }
                }
            })
            .expect("the system can start a thread");
        Self { orders }
    }

    /// Listens to what arrives on the returned channel. `reply` runs once, after `Audio::Over`.
    /// Both callbacks run on the engine's thread.
    pub fn listen(
        &self,
        request: Request,
        progress: impl Fn(Progress) + Send + 'static,
        reply: impl FnOnce(Result<Heard, String>) + Send + 'static,
    ) -> Sender<Audio> {
        let (ear, audio) = channel();
        let job = Job { request, audio, progress: Box::new(progress), reply: Box::new(reply) };
        if let Err(lost) = self.orders.send(Order::Listen(job))
            && let Order::Listen(job) = lost.0
        {
            (job.reply)(Err("The speech engine stopped. Quit Yono and open it again.".into()));
        }
        ear
    }

    /// Writes English with the large model in `file`, or not any more. Until it is loaded, which takes seconds, the
    /// small one goes on.
    pub fn use_large(&self, file: Option<PathBuf>, failed: impl FnOnce(String) + Send + 'static) {
        self.orders.send(Order::Large(file, Box::new(failed))).ok();
    }
}

/// The models, loaded as they are asked for.
pub struct Library {
    folder: Folder,
    /// Most recently used first.
    loaded: Vec<(&'static str, Rc<tinyasr::Models>)>,
    language_id: Option<tinyasr::lid::Model>,
    large: Slot,
}

enum Slot {
    Empty,
    Coming(Receiver<Large>),
    Here(Box<Large>),
}

impl Library {
    pub fn new(folder: Folder) -> Self {
        Self { folder, loaded: Vec::new(), language_id: None, large: Slot::Empty }
    }

    /// The model that knows `language`.
    pub fn get(&mut self, language: &str) -> Result<Rc<tinyasr::Models>, String> {
        let pack = packs::of(language).ok_or_else(|| format!("Yono doesn't know the language \"{language}\"."))?;
        let found = match self.loaded.iter().position(|(name, _)| *name == pack.name) {
            Some(i) => self.loaded.remove(i),
            None => (pack.name, Rc::new(self.load(pack)?)),
        };
        self.loaded.insert(0, found);
        self.loaded.truncate(2);
        Ok(self.loaded[0].1.clone())
    }

    pub fn load(&self, pack: &Pack) -> Result<tinyasr::Models, String> {
        let asr = if packs::bundled(pack) {
            unzip(BUNDLED)?
        } else {
            let file = std::fs::read(self.folder.path(pack)).map_err(|_| "Download this language again in Yono.".to_owned())?;
            unzip(&file)?
        };
        let mut models = tinyasr::Models::load(tinyasr::Files { asr: &asr, vad: &unzip(VAD)? })?;
        models.set_para(Some(&unzip(PARAGRAPHS)?))?;
        models.set_threads(THREADS);
        Ok(models)
    }

    fn load_large(&mut self, file: PathBuf, failed: Told) {
        let (ready, coming) = channel();
        self.large = Slot::Coming(coming);
        std::thread::spawn(move || match read_large(&file) {
            Ok(large) => drop(ready.send(large)),
            Err(e) => failed(e),
        });
    }

    /// The large model, if it is ready and knows `language`.
    fn large(&mut self, language: &str) -> Option<&mut Large> {
        if let Slot::Coming(coming) = &self.large {
            // A script's clock is faster than loading.
            let coming = if rune::is_headless() { coming.recv().map_err(|_| TryRecvError::Disconnected) } else { coming.try_recv() };
            match coming {
                Ok(large) => self.large = Slot::Here(Box::new(large)),
                Err(TryRecvError::Disconnected) => self.large = Slot::Empty,
                Err(TryRecvError::Empty) => {}
            }
        }
        match &mut self.large {
            Slot::Here(large) if language == large::LANGUAGE && !large.failed => Some(large),
            _ => None,
        }
    }

    /// Which of `languages` is spoken. None without speech.
    pub fn detect(&mut self, samples: &[f32], languages: &[String]) -> Result<Option<String>, String> {
        if self.language_id.is_none() {
            let mut model = tinyasr::lid::Model::from_bytes(&unzip(LANGUAGE_ID)?)?;
            model.set_vad(&unzip(VAD)?)?;
            self.language_id = Some(model);
        }
        let candidates: Vec<&str> = languages.iter().map(String::as_str).collect();
        // The first half minute in which someone speaks tells as much as the whole.
        let detect = |part: &[f32]| self.language_id.as_ref().and_then(|m| m.detect(part, &candidates));
        Ok(samples.chunks(WINDOW).find_map(detect).map(|(language, _)| language))
    }
}

pub fn read_large(file: &Path) -> Result<Large, String> {
    Large::load(file, &unzip(VAD)?)
}

pub fn unzip(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(bytes.len() * 5 / 4);
    flate2::read::GzDecoder::new(bytes).read_to_end(&mut out).map_err(|e| format!("The speech model is damaged: {e}"))?;
    Ok(out)
}

/// The audio of one take as it arrives.
struct Ear<'a> {
    audio: &'a Receiver<Audio>,
    samples: Vec<f32>,
    over: bool,
    cut: bool,
}

impl Ear<'_> {
    /// Waits for more and takes all there is. None when the take was cancelled.
    fn wait(&mut self) -> Option<()> {
        let mut next = self.audio.recv().ok()?;
        loop {
            match next {
                Audio::Heard(more) => {
                    let room = LONGEST.saturating_sub(self.samples.len());
                    self.cut |= more.len() > room;
                    self.samples.extend_from_slice(&more[..more.len().min(room)]);
                }
                Audio::Over => {
                    self.over = true;
                    return Some(());
                }
            }
            match self.audio.try_recv() {
                Ok(more) => next = more,
                Err(_) => return Some(()),
            }
        }
    }
}

/// Follows one take from its first sample to its text. None when it was cancelled.
fn listen(models: &mut Library, job: &Job) -> Result<Option<Heard>, String> {
    let languages = &job.request.languages;
    let mut ear = Ear { audio: &job.audio, samples: Vec::new(), over: false, cut: false };
    let mut language = (languages.len() == 1).then(|| languages[0].clone());

    // While the user speaks, not after. A failure is reported when there is something to write.
    if let Some(language) = &language {
        models.get(language).ok();
    }

    let mut enough = TELLING;
    while !ear.over {
        if ear.wait().is_none() {
            return Ok(None);
        }
        // The large model reads a long take while it is spoken, even if nothing is typed before its end.
        if job.request.typing != Typing::AtEnd || language.as_deref().is_some_and(|l| models.large(l).is_some()) {
            if language.is_none() && ear.samples.len() >= enough {
                language = models.detect(&ear.samples[ear.samples.len().saturating_sub(WINDOW)..], languages)?;
                enough = ear.samples.len() + SECOND;
            }
            if let Some(language) = language {
                let model = models.get(&language)?;
                let large = models.large(&language);
                return std::thread::scope(|threads| by_sentence(threads, &model, large, &language, ear, job));
            }
        }
    }
    if ear.samples.len() < SHORTEST {
        return Ok(Some(Heard::default()));
    }
    if language.is_none() {
        language = models.detect(&ear.samples, languages)?;
    }
    let Some(language) = language else { return Ok(Some(Heard::default())) };
    let model = models.get(&language)?;
    if let Some(large) = models.large(&language) {
        return std::thread::scope(|threads| by_sentence(threads, &model, Some(large), &language, ear, job));
    }
    let seen = job.request.screen.as_ref().and_then(|s| s.recv_timeout(READING).ok()).unwrap_or_default();
    let names = Names::new(&job.request.words, &seen, &model, &language);
    let text = transcribe(&model, &ear.samples, &language, &names)?;
    Ok(Some(Heard { rest: text.clone(), text, language, cut: ear.cut }))
}

/// What writes a take while it is spoken.
enum Scribe<'m> {
    Small(Box<tinyasr::Session<'m>>),
    Large(Box<Live<'m>>),
}

impl<'m> Scribe<'m> {
    fn new(models: &'m tinyasr::Models, large: Option<&'m mut Large>, language: &str, typing: Typing) -> Result<Self, String> {
        match large {
            Some(large) => Ok(Self::Large(Box::new(Live::new(large, typing)))),
            None => Self::small(models, language),
        }
    }

    fn small(models: &'m tinyasr::Models, language: &str) -> Result<Self, String> {
        Ok(Self::Small(Box::new(tinyasr::Session::new(models, language, tinyasr::Options::default())?)))
    }

    fn set_names(&mut self, names: &Names) {
        match self {
            Self::Small(session) => session.set_context_phrases(&phrases(names), tinyasr::DEFAULT_CONTEXT_SCORE),
            Self::Large(live) => live.set_names(&names.all),
        }
    }

    /// Hears `samples`, and with `over` the end of the take.
    fn hear(self, samples: &[f32], over: bool, models: &'m tinyasr::Models, language: &str, names: &Names) -> Result<(Self, Vec<tinyasr::Event>), String> {
        match self {
            Self::Small(mut session) => {
                let mut events = session.push(samples);
                if over {
                    events.extend(session.finish());
                }
                Ok((Self::Small(session), events))
            }
            Self::Large(mut live) => {
                let result = live.hear(samples, over);
                let mut events = live.events();
                let Err(e) = result else { return Ok((Self::Large(live), events)) };
                // Nothing the user said may be lost: the small model takes over from here.
                eprintln!("yono: the large model failed: {e}");
                let mut small = Self::small(models, language)?;
                small.set_names(names);
                let (small, more) = small.hear(&live.into_audio(), over, models, language, names)?;
                events.extend(more);
                Ok((small, events))
            }
        }
    }
}

/// Reports sentences as they are finished, and maybe the words before that, and answers with the rest.
fn by_sentence<'a>(
    threads: &'a std::thread::Scope<'a, '_>,
    models: &'a tinyasr::Models,
    large: Option<&'a mut Large>,
    language: &'a str,
    mut ear: Ear,
    job: &Job,
) -> Result<Option<Heard>, String> {
    let typing = job.request.typing;
    let mut scribe = Scribe::new(models, large, language, typing)?;
    let mut names = Names::new(&job.request.words, &Seen::new(), models, language);
    scribe.set_names(&names);
    // Finding the names in a full window takes a tenth of a second: too long to stop listening for.
    let look = |seen: Seen| {
        let (found, names) = channel();
        let words = job.request.words.clone();
        threads.spawn(move || found.send(Names::new(&words, &seen, models, language)));
        names
    };
    let mut screen = job.request.screen.as_ref();
    let mut coming: Option<Receiver<Names>> = None;
    // All of it, what is not reported as finished, and the last guess of the words after that.
    let (mut text, mut rest, mut guess) = (String::new(), String::new(), String::new());
    let report = |text: &str, finished| (job.progress)(Progress { text: text.to_owned(), finished, language: language.to_owned() });
    loop {
        // The last pass is worth a short wait.
        let patience = if ear.over { READING } else { Duration::ZERO };
        if let Some(seen) = screen.and_then(|s| s.recv_timeout(patience).ok()) {
            screen = None;
            coming = Some(look(seen));
        }
        if let Some(new) = coming.as_ref().and_then(|c| c.recv_timeout(patience).ok()) {
            coming = None;
            names = new;
            scribe.set_names(&names);
        }
        let events;
        (scribe, events) = scribe.hear(&ear.samples, ear.over, models, language, &names)?;
        ear.samples.clear();
        for event in events {
            match event {
                tinyasr::Event::Commit(words) if !words.is_empty() => {
                    let sentence = names.mend(&joined(&words));
                    text::append(&mut text, &sentence);
                    // The app does the last words together with the end.
                    if ear.over || typing == Typing::AtEnd {
                        text::append(&mut rest, &sentence);
                    } else {
                        report(&sentence, true);
                    }
                    guess.clear();
                }
                tinyasr::Event::Partial { mut open, tail } if typing == Typing::Instant && !ear.over => {
                    // The last words, which only the quick pass has heard so far.
                    open.extend(tail);
                    let next = text::unended(&joined(&open)).to_owned();
                    let whole = text::whole(&guess, &next);
                    if !whole.is_empty() {
                        report(&names.mend(whole), false);
                    }
                    guess = next;
                }
                tinyasr::Event::Partial { open, .. } if typing == Typing::ByWord && !ear.over => {
                    let next = joined(&open);
                    let sure = text::settled(&guess, &next);
                    if !sure.is_empty() {
                        report(&names.mend(sure), false);
                    }
                    guess = next;
                }
                _ => {}
            }
        }
        if ear.over {
            return Ok(Some(Heard { text, rest, language: language.to_owned(), cut: ear.cut }));
        }
        if ear.wait().is_none() {
            return Ok(None);
        }
    }
}

fn joined(words: &[tinyasr::Word]) -> String {
    text::join(words.iter().map(|w| (w.text.as_str(), w.join)))
}

fn phrases(names: &Names) -> Vec<&str> {
    names.all.iter().map(String::as_str).collect()
}

/// A finished recording, with full context.
pub fn transcribe(models: &tinyasr::Models, samples: &[f32], language: &str, names: &Names) -> Result<String, String> {
    let mut run = tinyasr::Transcription::new(models, language, tinyasr::DEFAULT_BEAM)?;
    run.set_context_phrases(&phrases(names), tinyasr::DEFAULT_CONTEXT_SCORE);
    run.push(samples);
    run.finish();
    Ok(names.mend(&joined(&run.flatten().collect::<Vec<_>>())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    const SHORT: &str = "Hey, can you move the design review to Thursday afternoon? I will send the updated notes before lunch.";

    fn fixture(name: &str) -> Vec<f32> {
        crate::mic::read_wav(format!("{}/tests/fixtures/{name}.wav", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    fn library() -> Library {
        Library::new(Folder("/nonexistent".into()))
    }

    /// Speaks `samples` to a new engine in 100 ms pieces.
    fn speak(request: Request, samples: &[f32]) -> (Heard, Vec<Progress>) {
        let engine = Engine::start(Folder("/nonexistent".into()), "en".into());
        // An empty take is answered once the model is loaded, so the real one is heard live.
        let (ready, loaded) = channel();
        engine.listen(self::request(&["en"], Typing::AtEnd), |_| {}, move |r| ready.send(r.is_ok()).unwrap()).send(Audio::Over).unwrap();
        assert!(loaded.recv_timeout(Duration::from_secs(20)).unwrap());
        let (progress, (answer, answered)) = (Arc::new(Mutex::new(Vec::new())), channel());
        let seen = progress.clone();
        let ear = engine.listen(request, move |p| seen.lock().unwrap().push(p), move |r| answer.send(r).unwrap());
        for piece in samples.chunks(1600) {
            ear.send(Audio::Heard(piece.to_vec())).unwrap();
            std::thread::sleep(Duration::from_millis(4));
        }
        ear.send(Audio::Over).unwrap();
        let heard = answered.recv_timeout(Duration::from_secs(20)).unwrap().unwrap();
        let progress = progress.lock().unwrap().clone();
        (heard, progress)
    }

    fn request(languages: &[&str], typing: Typing) -> Request {
        Request { languages: languages.iter().map(|&l| l.to_owned()).collect(), typing, words: Vec::new(), screen: None }
    }

    #[test]
    fn transcribes_speech_and_hears_nothing_in_silence() {
        let models = library().get("en").unwrap();
        assert_eq!(models.langs(), packs::PACKS[0].languages.iter().map(|(code, _)| *code).collect::<Vec<_>>());
        assert_eq!(transcribe(&models, &fixture("short"), "en", &Names::default()).unwrap(), SHORT);
        assert_eq!(transcribe(&models, &vec![0.0; 32_000], "en", &Names::default()).unwrap(), "");
        assert_eq!(transcribe(&models, &[], "en", &Names::default()).unwrap(), "");
        assert!(library().get("xx").is_err());
        assert!(library().get("fr").is_err(), "not downloaded");
    }

    #[test]
    fn sentences_and_the_rest_make_up_the_whole_text() {
        // A pause after the first sentence, so it is final before the second.
        let (short, mut both) = (fixture("short"), Vec::new());
        both.extend_from_slice(&short);
        both.extend(std::iter::repeat_n(0.0, SECOND * 2));
        both.extend_from_slice(&short);
        for typing in [Typing::BySentence, Typing::ByWord, Typing::Instant] {
            let (heard, progress) = speak(request(&["en"], typing), &both);
            assert_eq!(progress.iter().any(|p| !p.finished), typing != Typing::BySentence);
            // Typed the way the app does it.
            let (mut typed, mut erased) = (text::Typed::default(), 0);
            for p in progress {
                erased += if p.finished { typed.sentence(&p.text) } else { typed.words(&p.text) }.erase;
            }
            erased += typed.finish(&heard.rest).erase;
            assert_eq!(typed.into_text(), heard.text);
            assert_eq!(heard.text.matches("Thursday afternoon").count(), 2, "{}", heard.text);
            // Instantly means with more corrections.
            let most = heard.text.len() / if typing == Typing::Instant { 3 } else { 10 };
            assert!(erased < most, "{erased} corrected of {}", heard.text.len());
        }
    }

    #[test]
    fn my_words_are_heard_and_not_made_up() {
        let words = ["Coolify", "Umbrel", "Привет"].map(str::to_owned).to_vec();
        for typing in [Typing::AtEnd, Typing::BySentence, Typing::ByWord, Typing::Instant] {
            let without = speak(request(&["en"], typing), &fixture("names")).0.text;
            assert!(!without.contains("Coolify"), "the fixture tests nothing: {without}");
            let with = Request { words: words.clone(), ..request(&["en"], typing) };
            let text = speak(with, &fixture("names")).0.text;
            assert!(text.contains("Coolify and Umbrel"), "{typing:?}: {text}");
            let with = Request { words: words.clone(), ..request(&["en"], typing) };
            assert_eq!(speak(with, &fixture("short")).0.text, SHORT, "{typing:?}");
        }
    }

    /// Breaks after some reads.
    struct Broken(usize);

    impl large::Reads for Broken {
        fn read(&mut self, _: &[f32], _: &[String]) -> Result<Vec<tinyasr::Word>, String> {
            self.0 = self.0.checked_sub(1).ok_or("broken")?;
            Ok(Vec::new())
        }
    }

    #[test]
    fn the_small_model_takes_over_when_the_large_one_breaks() {
        let samples = fixture("short");
        // At once, and in the middle. Nothing heard so far is a reason to read again.
        for (reads, typings) in [(0, &[Typing::AtEnd, Typing::BySentence, Typing::Instant][..]), (1, &[Typing::AtEnd, Typing::Instant])] {
            for &typing in typings {
                let mut models = library();
                models.get("en").unwrap();
                models.large = Slot::Here(Box::new(Large::new(Box::new(Broken(reads)), &unzip(VAD).unwrap()).unwrap()));
                let ((ear, audio), wanted) = (channel(), request(&["en"], typing));
                for piece in samples.chunks(1600) {
                    ear.send(Audio::Heard(piece.to_vec())).unwrap();
                }
                ear.send(Audio::Over).unwrap();
                let job = Job { request: wanted, audio, progress: Box::new(|_| {}), reply: Box::new(|_| {}) };
                let heard = listen(&mut models, &job).unwrap().unwrap();
                assert!(heard.text.contains("design review to Thursday afternoon") && heard.text.contains("before lunch"), "{typing:?}: {}", heard.text);
                assert!(models.large("en").is_none(), "asked again");
            }
        }
    }

    #[test]
    fn long_silence_before_speech_is_no_problem() {
        let mut late = vec![0.0; SECOND * 31];
        late.extend(fixture("short"));
        for typing in [Typing::AtEnd, Typing::Instant] {
            assert!(speak(request(&["en", "ru"], typing), &late).0.text.contains("Thursday"), "{typing:?}");
        }
    }

    #[test]
    fn only_a_take_written_at_the_end_has_a_limit() {
        let (send, audio) = channel();
        let mut ear = Ear { audio: &audio, samples: vec![0.0; LONGEST - 10], over: false, cut: false };
        send.send(Audio::Heard(vec![0.0; 10])).unwrap();
        ear.wait().unwrap();
        assert!(!ear.cut);
        send.send(Audio::Heard(vec![0.0; 10])).unwrap();
        ear.wait().unwrap();
        assert!(ear.cut && ear.samples.len() == LONGEST);
    }

    #[test]
    fn names_on_screen_are_heard() {
        for typing in [Typing::AtEnd, Typing::BySentence, Typing::ByWord, Typing::Instant] {
            let (sees, screen) = channel();
            sees.send(vec![("We moved from Heroku to Coolify last week. The Umbrel box is next.".to_owned(), 1.0)]).unwrap();
            let text = speak(Request { screen: Some(screen), ..request(&["en"], typing) }, &fixture("names")).0.text;
            assert!(text.contains("Coolify and Umbrel"), "{typing:?}: {text}");
        }
    }

    #[test]
    fn picks_the_language_that_is_spoken() {
        for (file, language) in [("short", "en"), ("russian", "ru")] {
            for typing in [Typing::AtEnd, Typing::ByWord] {
                let (heard, _) = speak(request(&["en", "ru", "uk"], typing), &fixture(file));
                assert_eq!(heard.language, language, "{}", heard.text);
            }
        }
    }

    #[test]
    fn silence_and_cancelled_takes_say_nothing() {
        assert_eq!(speak(request(&["en", "ru"], Typing::ByWord), &vec![0.0; 48_000]).0.text, "");
        assert_eq!(speak(request(&["en"], Typing::ByWord), &[0.0; 100]).0.text, "");
        let engine = Engine::start(Folder("/nonexistent".into()), "en".into());
        let (answer, answered) = channel();
        drop(engine.listen(request(&["en"], Typing::AtEnd), |_| {}, move |r| answer.send(r).unwrap()));
        assert!(answered.recv_timeout(Duration::from_secs(5)).is_err(), "no reply after a cancel");
    }

    /// `cargo test --release speed -- --ignored --nocapture`
    #[test]
    #[ignore = "measures at the pace of real speech"]
    fn speed() {
        let samples = fixture("short");
        for (languages, typing) in [(&["en"][..], Typing::AtEnd), (&["en"], Typing::ByWord), (&["en", "ru"], Typing::ByWord)] {
            let engine = Engine::start(Folder("/nonexistent".into()), "en".into());
            std::thread::sleep(Duration::from_secs(1));
            let ((answer, answered), begun, cpu) = (channel(), std::time::Instant::now(), cpu_seconds());
            let ear = engine.listen(request(languages, typing), |_| {}, move |r| answer.send(r.unwrap()).unwrap());
            for piece in samples.chunks(1600) {
                ear.send(Audio::Heard(piece.to_vec())).unwrap();
                std::thread::sleep(Duration::from_millis(100));
            }
            let load = (cpu_seconds() - cpu) / begun.elapsed().as_secs_f64() * 100.0;
            let over = std::time::Instant::now();
            ear.send(Audio::Over).unwrap();
            let heard = answered.recv().unwrap();
            println!("{languages:?}, {typing:?}: {load:.0}% of one core, text {:?} after the end: {}", over.elapsed(), heard.text);
        }
    }

    fn large_model() -> PathBuf {
        std::env::var_os("YONO_LARGE").expect("YONO_LARGE is the model's file").into()
    }

    /// `YONO_LARGE=FILE cargo test large_model -- --ignored --nocapture`
    #[test]
    #[ignore = "needs the large model"]
    fn the_large_model_writes_in_every_way() {
        let mut models = library();
        models.get("en").unwrap();
        models.large = Slot::Here(Box::new(read_large(&large_model()).unwrap()));
        let words = ["Coolify", "Umbrel"].map(str::to_owned).to_vec();
        for typing in [Typing::AtEnd, Typing::BySentence, Typing::ByWord, Typing::Instant] {
            for (file, wanted) in [("short", SHORT), ("names", "We deploy everything on Coolify and Umbrel at home."), ("scratch", "Let's meet on Friday. Scratch that. Let's meet on Monday at 10.")] {
                let progress = Arc::new(Mutex::new(Vec::new()));
                let (seen, (ear, audio)) = (progress.clone(), channel());
                let request = Request { words: words.clone(), ..request(&["en"], typing) };
                let job = Job { request, audio, progress: Box::new(move |p| seen.lock().unwrap().push(p)), reply: Box::new(|_| {}) };
                let samples = fixture(file);
                std::thread::spawn(move || {
                    for piece in samples.chunks(1600) {
                        ear.send(Audio::Heard(piece.to_vec())).unwrap();
                        std::thread::sleep(Duration::from_millis(25));
                    }
                    ear.send(Audio::Over).unwrap();
                });
                let heard = listen(&mut models, &job).unwrap().unwrap();
                assert_eq!(heard.text, wanted, "{typing:?}");
                let mut typed = text::Typed::default();
                let progress = progress.lock().unwrap();
                assert_eq!(progress.is_empty(), typing == Typing::AtEnd || (typing == Typing::BySentence && !progress.iter().any(|p| p.finished)));
                for p in progress.iter() {
                    if p.finished { typed.sentence(&p.text) } else { typed.words(&p.text) };
                }
                typed.finish(&heard.rest);
                assert_eq!(typed.into_text(), wanted, "{typing:?}");
            }
        }
    }

    /// `YONO_LARGE=FILE YONO_LIST=FILE cargo test large_model_live -- --ignored --nocapture`: speaks the WAV files in the
    /// list as one take, at the pace of real speech, and prints what was typed and how late.
    #[test]
    #[ignore = "needs the large model, and as long as the speech takes"]
    fn large_model_live() {
        let list = std::fs::read_to_string(std::env::var_os("YONO_LIST").expect("YONO_LIST is a list of WAV files")).unwrap();
        let samples: Vec<f32> = list.lines().flat_map(|f| [crate::mic::read_wav(f).unwrap(), vec![0.0; SECOND / 2]].concat()).collect();
        let engine = Engine::start(Folder("/nonexistent".into()), "en".into());
        if std::env::var_os("YONO_LARGE").is_some() {
            engine.use_large(Some(large_model()), |e| panic!("{e}"));
        }
        std::thread::sleep(Duration::from_secs(5));
        let (begun, cpu, (answer, answered)) = (std::time::Instant::now(), cpu_seconds(), channel());
        let progress = Arc::new(Mutex::new(Vec::new()));
        let seen = progress.clone();
        let ear = engine.listen(request(&["en"], Typing::Instant), move |p| seen.lock().unwrap().push((begun.elapsed(), p)), move |r| answer.send(r.unwrap()).unwrap());
        for (i, piece) in samples.chunks(1600).enumerate() {
            std::thread::sleep((Duration::from_millis(100) * i as u32).saturating_sub(begun.elapsed()));
            ear.send(Audio::Heard(piece.to_vec())).unwrap();
        }
        let (over, load) = (std::time::Instant::now(), (cpu_seconds() - cpu) / begun.elapsed().as_secs_f64() * 100.0);
        ear.send(Audio::Over).unwrap();
        let heard = answered.recv().unwrap();
        let end = over.elapsed();
        let (mut typed, mut erased, mut gaps, mut last) = (text::Typed::default(), 0, Vec::new(), Duration::ZERO);
        for (at, p) in progress.lock().unwrap().iter() {
            erased += if p.finished { typed.sentence(&p.text) } else { typed.words(&p.text) }.erase;
            if !p.finished {
                gaps.push((*at - last).as_millis());
                last = *at;
            }
        }
        let corrected = typed.finish(&heard.rest).erase;
        // A comma or a capital may differ.
        assert_eq!(typed.into_text().split(' ').count(), heard.text.split(' ').count());
        gaps.sort();
        println!("{} s, {load:.0}% of one core, new words every {} ms (95%: {}), {erased} of {} characters corrected and {corrected} at the end, which took {end:?}", samples.len() / SECOND, gaps[gaps.len() / 2], gaps[gaps.len() * 95 / 100], heard.text.len());
        println!("TEXT {}", heard.text);
    }

    fn cpu_seconds() -> f64 {
        unsafe extern "C" {
            fn clock() -> std::ffi::c_ulong;
        }
        // SAFETY: takes nothing and returns this process's CPU time in microseconds.
        unsafe { clock() as f64 / 1e6 }
    }
}
