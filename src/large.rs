//! The large English model, for "More accurate". It knows only finished recordings, so while the user speaks it reads the
//! unfinished sentences again and again, and those that are finished go out and are not read any more.

use std::path::Path;
use std::sync::{Arc, Mutex, Once, PoisonError};
use std::time::Instant;

use tinyasr::{Event, Vad, VadState, Word};
use transcribe_cpp::{Model, ModelOptions, RunOptions, Session, SessionOptions};

use crate::names::Names;
use crate::packs::Pack;
use crate::store::Typing;
use crate::text;

/// The one language it knows.
pub const LANGUAGE: &str = "en";

pub static PACK: Pack = Pack {
    name: "parakeet-unified-en-0.6b-Q4_K_M",
    bytes: 477_274_496,
    blob: "d423a686500f18c57f9ff40295e79de3ecb2868a",
    languages: &[],
};

/// Samples that are speech or not together: 32 ms.
const CHUNK: usize = 512;
const SECOND: usize = 16_000 / CHUNK;
/// Kept from before the first word, which begins softly.
const LEAD: usize = SECOND / 2;
/// Speech needed before it is read. Less is a click, and the model would make words of it.
const ONSET: usize = 5;
/// How often it reads while the user speaks. Never more than a third of the time: see `Live::rest`.
const REFRESH: usize = 9;
/// Silence after which a word is surely over.
const PAUSE: usize = 8;
/// Silence that finishes a sentence with its full stop, which the model leaves out where the user seems to go on.
const END: usize = SECOND * 4 / 5;
/// Silence that finishes "scratch that" and the like: it should happen at once.
const COMMAND: usize = SECOND * 2 / 5;
/// Silence inside a take that sets such a command apart.
const APART: usize = SECOND * 3 / 10;
/// Silence that finishes any sentence.
const LONG_PAUSE: usize = SECOND * 3;
/// Audio heard after a sentence before it counts as finished. Until then its last words may still change.
const SURE: usize = SECOND * 3 / 2;
/// Sentences stay open while there is less than this to read: it writes better the more it hears.
const ENOUGH: usize = SECOND * 5;
/// The most read at once.
const LONGEST: usize = SECOND * 24;
/// More speech than this without a word was skipped: longer than any word, and the half second the model puts it late.
const MISSED: usize = SECOND * 2;
/// Read again before what comes after a finished sentence: on its own, "Scratch that. Let's meet" becomes "Scratch that's
/// meet".
const CONTEXT: usize = SECOND * 4;
/// Silence at the end of what is read: without it a last word can be missing.
const TAIL: usize = SECOND * 3 / 10;

/// Turns a recording into words, with their times.
pub trait Reads: Send {
    fn read(&mut self, samples: &[f32], names: &[String]) -> Result<Vec<Word>, String>;
}

pub struct Large {
    reader: Box<dyn Reads>,
    vad: Vad,
    /// It couldn't read something, and must not be used any more.
    pub failed: bool,
}

/// None while it loads, and once Yono quits.
struct Parakeet(Arc<Mutex<Option<Session>>>);

/// All that were loaded. A model that is still there when Yono quits makes it crash.
static LOADED: Mutex<Vec<Arc<Mutex<Option<Session>>>>> = Mutex::new(Vec::new());

/// Waits for a read or a load that is under way.
extern "C" fn unload() {
    for session in LOADED.lock().unwrap_or_else(PoisonError::into_inner).drain(..) {
        drop(session.lock().unwrap_or_else(PoisonError::into_inner).take());
    }
}

impl Parakeet {
    fn load(file: &Path) -> Result<Self, String> {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            transcribe_cpp::disable_logging();
            // Before `atexit`, so that what this sets up is taken down after the model.
            transcribe_cpp::devices();
            unsafe extern "C" {
                fn atexit(f: extern "C" fn()) -> std::ffi::c_int;
            }
            // SAFETY: `unload` doesn't unwind, and is there until the end.
            unsafe { atexit(unload) };
        });
        let this = Self(Arc::default());
        let mut session = this.0.lock().unwrap_or_else(PoisonError::into_inner);
        LOADED.lock().unwrap_or_else(PoisonError::into_inner).push(this.0.clone());
        let model = Model::load_with(file, &ModelOptions::default()).map_err(|e| e.to_string())?;
        // The graphics chip does the work. More threads only wait for it, with a whole core.
        let threads = if model.backend() == "cpu" { 4 } else { 1 };
        *session = Some(model.session_with(&SessionOptions { n_threads: threads, ..SessionOptions::default() }).map_err(|e| e.to_string())?);
        drop(session);
        Ok(this)
    }
}

impl Drop for Parakeet {
    fn drop(&mut self) {
        LOADED.lock().unwrap_or_else(PoisonError::into_inner).retain(|s| !Arc::ptr_eq(s, &self.0));
    }
}

impl Reads for Parakeet {
    fn read(&mut self, samples: &[f32], names: &[String]) -> Result<Vec<Word>, String> {
        let options = RunOptions { vocabulary: names.to_vec(), ..RunOptions::default() };
        let mut session = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let heard = session.as_mut().ok_or("Yono is quitting")?.run(samples, &options).map_err(|e| e.to_string())?;
        let seconds = |ms: i64| ms as f32 / 1000.0;
        Ok(heard.words.into_iter().map(|w| Word { text: w.text.trim().to_owned(), start: seconds(w.t0_ms), end: seconds(w.t1_ms), join: false }).collect())
    }
}

impl Large {
    /// Takes seconds. `vad`: the bytes of `silero_vad.onnx`.
    pub fn load(file: &Path, vad: &[u8]) -> Result<Self, String> {
        let mut parakeet = Parakeet::load(file)?;
        // The first time takes longer, so not when the user waits for it.
        parakeet.read(&[0.0; CHUNK * SECOND], &[])?;
        Self::new(Box::new(parakeet), vad)
    }

    pub fn new(reader: Box<dyn Reads>, vad: &[u8]) -> Result<Self, String> {
        Ok(Self { reader, vad: Vad::from_onnx(vad)?, failed: false })
    }

    /// A finished recording.
    pub fn transcribe(&mut self, samples: &[f32], names: &Names) -> Result<String, String> {
        let mut live = Live::new(self, Typing::AtEnd);
        live.set_names(&names.all);
        live.hear(samples, true)?;
        let words: Vec<_> = live.events().into_iter().filter_map(|e| if let Event::Commit(words) = e { Some(words) } else { None }).flatten().collect();
        Ok(names.mend(&text::join(words.iter().map(|w| (w.text.as_str(), w.join)))))
    }
}

/// One take. Reports what `tinyasr::Session` does.
pub struct Live<'l> {
    large: &'l mut Large,
    names: Vec<String>,
    /// `AtEnd` reads as little as it can, and `BySentence` finishes sentences as soon as it can.
    typing: Typing,
    /// Less than a chunk.
    pending: Vec<f32>,
    vad: VadState,
    speaking: bool,
    /// What isn't finished, in whole chunks.
    audio: Vec<f32>,
    /// Which of its chunks are speech.
    voiced: Vec<bool>,
    /// Its first chunks are finished, and only there as context.
    context: usize,
    /// The words in it, with times from its start.
    open: Vec<Word>,
    /// How many of them the last two reads agree on.
    steady: usize,
    /// How much speech in a row has no words even after a second look, such as singing.
    wordless: usize,
    /// Chunks since someone spoke.
    quiet: usize,
    /// There is speech that wasn't read to its end.
    unread: bool,
    /// Chunks since the last read, and how many there have to be before the next.
    since: usize,
    rest: usize,
    events: Vec<Event>,
}

impl<'l> Live<'l> {
    pub fn new(large: &'l mut Large, typing: Typing) -> Self {
        Self {
            large,
            names: Vec::new(),
            typing,
            pending: Vec::new(),
            vad: VadState::new(),
            speaking: false,
            audio: Vec::new(),
            voiced: Vec::new(),
            context: 0,
            open: Vec::new(),
            steady: 0,
            wordless: 0,
            quiet: 0,
            unread: false,
            since: 0,
            rest: REFRESH,
            events: Vec::new(),
        }
    }

    pub fn set_names(&mut self, names: &[String]) {
        self.names = names.to_vec();
    }

    /// Takes 16 kHz audio of any length, and with `over` the end of the take. After an error, `into_audio` has what is
    /// not written.
    pub fn hear(&mut self, samples: &[f32], over: bool) -> Result<(), String> {
        self.pending.extend_from_slice(samples);
        let whole = self.pending.len() / CHUNK * CHUNK;
        let chunks: Vec<f32> = self.pending.drain(..whole).collect();
        let mut chunks = chunks.as_chunks::<CHUNK>().0.iter();
        while let Some(chunk) = chunks.next() {
            if let Err(e) = self.chunk(chunk) {
                self.audio.extend(chunks.as_slice().as_flattened());
                return Err(e);
            }
        }
        if over {
            return self.finish();
        }
        if self.typing == Typing::AtEnd {
            return Ok(());
        }
        if self.unread && self.spoken() >= ONSET && (self.since >= self.rest || self.quiet >= PAUSE) {
            self.read()?;
            if self.typing == Typing::BySentence || self.voiced.len() - self.context >= ENOUGH {
                self.finish_sentences();
            }
            let open = self.open.clone();
            self.events.push(Event::Partial { open, tail: Vec::new() });
        }
        let end = if self.open.len().checked_sub(1).and_then(|i| self.command(i)).is_some() { COMMAND } else { END };
        if self.quiet >= end && !self.unread && self.open.last().is_some_and(ends_sentence) {
            self.finish_all();
        }
        Ok(())
    }

    /// What is new since the last call.
    pub fn events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    fn finish(&mut self) -> Result<(), String> {
        let part = std::mem::take(&mut self.pending);
        self.audio.extend_from_slice(&part);
        self.audio.resize(self.audio.len().next_multiple_of(CHUNK), 0.0);
        self.voiced.resize(self.audio.len() / CHUNK, self.speaking);
        if self.unread && self.spoken() >= ONSET {
            self.read()?;
        }
        // Without one where the user might go on. Here they are done, and the small model ends with one too.
        if let Some(last) = self.open.last_mut().filter(|w| w.text.ends_with(char::is_alphanumeric)) {
            last.text.push('.');
        }
        self.finish_all();
        Ok(())
    }

    /// The audio that isn't written yet.
    pub fn into_audio(mut self) -> Vec<f32> {
        self.audio.drain(..self.context * CHUNK);
        self.audio.append(&mut self.pending);
        self.audio
    }

    fn spoken(&self) -> usize {
        self.voiced[self.context..].iter().filter(|v| **v).count()
    }

    fn chunk(&mut self, chunk: &[f32; CHUNK]) -> Result<(), String> {
        let speech = self.large.vad.chunk(&mut self.vad, chunk);
        self.speaking = speech > if self.speaking { 0.35 } else { 0.5 };
        self.audio.extend_from_slice(chunk);
        self.voiced.push(self.speaking);
        self.since += 1;
        if self.speaking {
            (self.quiet, self.unread) = (0, true);
        } else {
            self.quiet += 1;
        }
        let long = self.voiced.len() - self.context >= LONGEST;
        if self.quiet >= LONG_PAUSE || (long && self.spoken() < ONSET) {
            if self.unread && self.spoken() >= ONSET {
                self.read()?;
            }
            self.finish_all();
        } else if long {
            if self.unread {
                self.read()?;
            }
            self.cut();
        }
        if self.quiet > LEAD && self.spoken() == 0 {
            self.forget(self.voiced.len() - LEAD, 0);
        }
        Ok(())
    }

    fn read(&mut self) -> Result<(), String> {
        let begun = Instant::now();
        let mut words = self.words(0, false)?;
        // Sometimes the model skips seconds of speech, mostly when it starts in the middle of a sentence. It hears them
        // when it starts there, or with a little silence before it.
        let (missed, from) = self.missed(&words);
        if missed > MISSED && missed > self.wordless {
            let mut again = self.words(from, true)?;
            let before = words.partition_point(|w| w.start <= seconds(from));
            if before > 0 && again.first().is_some_and(|w| text::same(&w.text, &words[before - 1].text)) {
                again.remove(0);
            }
            again.splice(0..0, words[..before].iter().cloned());
            let (still, _) = self.missed(&again);
            if still * 2 < missed {
                words = again;
            }
            self.wordless = still.min(missed);
        }
        // Nothing at all, after there were words, is a mistake.
        if !words.is_empty() {
            std::mem::swap(&mut self.open, &mut words);
            self.set_commands_apart();
            self.steady = self.open.iter().zip(&words).take_while(|(new, old)| new.text == old.text).count();
        }
        self.since = 0;
        self.rest = REFRESH.max(2 * (begun.elapsed().as_secs_f32() / seconds(1)) as usize);
        self.unread = self.quiet < PAUSE;
        Ok(())
    }

    /// The command, such as "scratch that", that ends with this word.
    fn command(&self, word: usize) -> Option<text::Command> {
        text::is_command(&format!("{} {}", self.open[word.checked_sub(1)?].text, self.open[word].text))
    }

    /// The model often writes no punctuation around "scratch that", even when the user pauses there.
    fn set_commands_apart(&mut self) {
        let bare = |w: &Word| w.text.ends_with(char::is_alphanumeric);
        for (i, command) in (1..self.open.len()).filter_map(|i| Some((i, self.command(i)?))).collect::<Vec<_>>() {
            let pause = |word| self.pause_after(word).is_some_and(|(_, long)| long >= APART);
            let before = i.checked_sub(2);
            let begins = before.is_none_or(|b| !bare(&self.open[b]) || pause(b));
            let ends = if i + 1 < self.open.len() { pause(i) } else { self.quiet >= PAUSE };
            // "I want to scratch that ... from the list."
            let meant = begins || before.is_some_and(|b| command.follows(&self.open[b].text));
            if ends && meant && bare(&self.open[i]) {
                self.open[i].text.push('.');
            }
            if let Some(b) = before.filter(|&b| (ends || command.goes_on()) && begins && bare(&self.open[b])) {
                self.open[b].text.push(',');
            }
        }
    }

    /// Reads what comes after `from` chunks. `again`: differently than the first time.
    fn words(&mut self, from: usize, again: bool) -> Result<Vec<Word>, String> {
        let lead = if again && from == 0 { LEAD / 2 } else { 0 };
        let mut samples = vec![0.0; lead * CHUNK];
        samples.extend_from_slice(&self.audio[from * CHUNK..]);
        samples.resize(samples.len() + TAIL.saturating_sub(self.quiet) * CHUNK, 0.0);
        let mut words = self.large.reader.read(&samples, &self.names).inspect_err(|_| self.large.failed = true)?;
        for word in &mut words {
            word.start += seconds(from) - seconds(lead);
            word.end += seconds(from) - seconds(lead);
        }
        words.retain(|w| !w.text.is_empty() && (self.context == 0 || w.start >= seconds(self.context)));
        Ok(words)
    }

    /// The most chunks of speech in a row for which there is no word, and where they start.
    fn missed(&self, words: &[Word]) -> (usize, usize) {
        let (mut from, mut most) = (self.context, (0, 0));
        for end in words.iter().map(|w| w.start).chain([f32::INFINITY]) {
            let to = ((end / seconds(1)) as usize).clamp(from, self.voiced.len());
            most = most.max((self.voiced[from..to].iter().filter(|v| **v).count(), from));
            from = to;
        }
        most
    }

    /// Finishes the sentences after which the user went on.
    fn finish_sentences(&mut self) {
        let heard = seconds(self.voiced.len());
        let sure = |i: usize| ends_sentence(&self.open[i]) && self.open[i].end + seconds(SURE) <= heard;
        let last = (0..self.steady.min(self.open.len().saturating_sub(1))).rev().filter(|&i| sure(i)).find_map(|i| Some((i, self.pause_after(i)?)));
        if let Some((i, (at, _))) = last {
            self.finish_words(i + 1, at, CONTEXT);
        }
    }

    fn finish_all(&mut self) {
        self.finish_words(self.open.len(), self.voiced.len().saturating_sub(LEAD.min(self.quiet)), 0);
        self.unread = false;
    }

    /// Makes room in a sentence that goes on for longer than can be read at once.
    fn cut(&mut self) {
        let between = 0..self.open.len().saturating_sub(1);
        let sentence = between.clone().rev().filter(|&i| ends_sentence(&self.open[i])).find_map(|i| Some((i, self.pause_after(i)?)));
        if let Some((i, (at, _))) = sentence {
            return self.finish_words(i + 1, at, CONTEXT);
        }
        let half = self.context + (self.voiced.len() - self.context) / 2;
        let pauses = between.filter_map(|i| Some((i, self.pause_after(i)?))).filter(|(_, (at, _))| *at >= half);
        if let Some((i, (at, _))) = pauses.max_by_key(|(_, (_, long))| *long) {
            return self.finish_words(i + 1, at, CONTEXT);
        }
        // Not even a short one: where it is least loud.
        let loud = |i: usize| self.audio[i * CHUNK..(i + 1) * CHUNK].iter().map(|x| x * x).sum::<f32>();
        let at = (half..self.voiced.len()).min_by(|&a, &b| loud(a).total_cmp(&loud(b))).unwrap_or(half);
        self.finish_words(self.open.iter().take_while(|w| w.start < seconds(at)).count(), at, CONTEXT);
    }

    /// The longest silence between a word and the next: where to cut, and how long it is. The model puts words up to half
    /// a second late, so it is looked for from the start of the word.
    fn pause_after(&self, word: usize) -> Option<(usize, usize)> {
        let chunk = |t: f32| ((t / seconds(1)) as usize).min(self.voiced.len());
        let (from, to) = (chunk(self.open[word].start), chunk(self.open[word + 1].start));
        let (mut best, mut long) = (None, 0);
        for i in from..to {
            long = if self.voiced[i] { 0 } else { long + 1 };
            if long > best.map_or(0, |(_, l)| l) {
                best = Some((i + 1 - (long / 2).min(LEAD), long));
            }
        }
        best
    }

    /// The first `count` words are finished, and the audio up to `at`. `context`: how much of it to read again.
    fn finish_words(&mut self, count: usize, at: usize, context: usize) {
        let words: Vec<Word> = self.open.drain(..count).collect();
        if !words.is_empty() {
            self.events.push(Event::Commit(words));
        }
        self.steady = self.steady.saturating_sub(count);
        // From a pause, if there is one: the model may skip speech when it starts in the middle of a word.
        let from = at.saturating_sub(context);
        let from = (from..at).find(|&i| !self.voiced[i]).filter(|&i| i + SECOND < at).unwrap_or(from);
        self.forget(from, at - from);
    }

    fn forget(&mut self, chunks: usize, context: usize) {
        self.audio.drain(..chunks * CHUNK);
        self.voiced.drain(..chunks);
        (self.context, self.wordless) = (context, 0);
        for word in &mut self.open {
            word.start -= seconds(chunks);
            word.end -= seconds(chunks);
        }
    }
}

fn ends_sentence(word: &Word) -> bool {
    word.text.trim_end_matches(['"', '\u{201d}', ')']).ends_with(['.', '!', '?'])
}

fn seconds(chunks: usize) -> f32 {
    (chunks * CHUNK) as f32 / 16_000.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Library, VAD, unzip};
    use crate::packs::Folder;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// The small model in place of the large one, which tests don't have.
    struct Stand {
        models: tinyasr::Models,
        reads: Arc<AtomicUsize>,
        /// Writes nothing for this many seconds, when a long take starts with a loud sound.
        skips: f32,
        /// Writes no punctuation.
        bare: bool,
    }

    impl Reads for Stand {
        fn read(&mut self, samples: &[f32], _: &[String]) -> Result<Vec<Word>, String> {
            self.reads.fetch_add(1, Ordering::Relaxed);
            assert!(samples.len() <= (LONGEST + CONTEXT + TAIL) * CHUNK, "{} samples at once", samples.len());
            let mut run = tinyasr::Transcription::new(&self.models, "en", 1)?;
            run.push(samples);
            run.finish();
            let skips = if samples.len() > 12 * 16_000 && samples[..1600].iter().any(|x| x.abs() > 0.05) { self.skips } else { 0.0 };
            let mut words: Vec<Word> = run.flatten().filter(|w| w.start >= skips).collect();
            if self.bare {
                words.iter_mut().for_each(|w| w.text.retain(|c| !".,!?".contains(c)));
            }
            Ok(words)
        }
    }

    fn stand(skips: f32) -> (Large, Arc<AtomicUsize>) {
        stand_in(skips, false)
    }

    fn stand_in(skips: f32, bare: bool) -> (Large, Arc<AtomicUsize>) {
        let reads = Arc::<AtomicUsize>::default();
        let models = Library::new(Folder("/nonexistent".into())).load(&crate::packs::PACKS[0]).unwrap();
        (Large::new(Box::new(Stand { models, reads: reads.clone(), skips, bare }), &unzip(VAD).unwrap()).unwrap(), reads)
    }

    fn short() -> Vec<f32> {
        crate::mic::read_wav(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/short.wav")).unwrap()
    }

    /// `times` times the same two sentences, with pauses of `pause` seconds.
    fn long(times: usize, pause: f32) -> Vec<f32> {
        let mut all = Vec::new();
        for _ in 0..times {
            all.extend(short());
            all.resize(all.len() + (pause * 16_000.0) as usize, 0.0);
        }
        all
    }

    /// The text, and how often some of it was finished before the end.
    fn hear(large: &mut Large, samples: &[f32], typing: Typing) -> (String, usize) {
        let (mut live, mut text, mut before) = (Live::new(large, typing), String::new(), 0);
        for (i, piece) in samples.chunks(1600).enumerate() {
            live.hear(piece, (i + 1) * 1600 >= samples.len()).unwrap();
            for event in live.events() {
                if let Event::Commit(words) = event {
                    before += usize::from((i + 1) * 1600 < samples.len());
                    text::append(&mut text, &text::join(words.iter().map(|w| (w.text.as_str(), w.join))));
                }
            }
        }
        (text, before)
    }

    #[test]
    fn a_long_take_is_finished_part_by_part_and_whole() {
        let samples = long(6, 0.4);
        for typing in [Typing::Instant, Typing::BySentence, Typing::AtEnd] {
            let (text, before) = hear(&mut stand(0.0).0, &samples, typing);
            for part in ["design review to Thursday", "updated notes before lunch"] {
                assert_eq!(text.matches(part).count(), 6, "{text}");
            }
            assert!(before >= if typing == Typing::BySentence { 5 } else { 1 }, "{before}");
        }
    }

    #[test]
    fn silence_is_not_read_and_ends_a_sentence() {
        let (mut large, reads) = stand(0.0);
        assert_eq!(hear(&mut large, &vec![0.0; 16_000 * 40], Typing::Instant), (String::new(), 0));
        assert_eq!(reads.load(Ordering::Relaxed), 0);
        let (text, before) = hear(&mut large, &long(1, 5.0), Typing::Instant);
        assert!(text.contains("Thursday") && text.ends_with("lunch.") && before > 0, "{text}");
        let so_far = reads.load(Ordering::Relaxed);
        hear(&mut large, &long(1, 25.0), Typing::Instant);
        // While the user speaks, as often as the computer manages, and then a few times more.
        let most = short().len() / (REFRESH * CHUNK) + 6;
        assert!(reads.load(Ordering::Relaxed) - so_far <= most, "read again in silence");
    }

    #[test]
    fn skipped_speech_is_read_again() {
        let (text, _) = hear(&mut stand(5.0).0, &long(3, 0.2), Typing::AtEnd);
        assert_eq!(text.matches("Thursday").count(), 3, "{text}");
    }

    #[test]
    fn a_pause_sets_scratch_that_apart() {
        let said = crate::mic::read_wav(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/scratch.wav")).unwrap();
        for typing in [Typing::Instant, Typing::AtEnd] {
            let (text, _) = hear(&mut stand_in(0.0, true).0, &said, typing);
            assert!(text.contains("Friday, Scratch that. Let"), "{text}");
        }
    }
}
