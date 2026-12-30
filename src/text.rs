//! From recognised words to the text that gets pasted.

use serde::{Deserialize, Serialize};

/// Writes `to` wherever the transcription says `from`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Replacement {
    pub from: String,
    pub to: String,
}

/// How a dictation is written in one app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    #[default]
    Usual,
    /// No full stop at the very end, as in a chat.
    Open,
    /// Small letters and no punctuation.
    Plain,
}

impl Style {
    /// `text` as it is written in this style. All of the dictation, never a part.
    pub fn write(self, text: &str) -> String {
        match self {
            Self::Usual => text.to_owned(),
            Self::Open => {
                let last = text.rsplit(char::is_whitespace).next().unwrap_or_default();
                // Not the one of "p.m.", or of three.
                let stop = last.ends_with('.') && last.matches('.').count() == 1;
                text[..text.len() - usize::from(stop)].to_owned()
            }
            Self::Plain => {
                let mut out = String::with_capacity(text.len());
                let mut chars = text.chars().peekable();
                while let Some(c) = chars.next() {
                    // "3.5", "10:30" and "example.com" keep theirs.
                    let inside = out.ends_with(char::is_alphanumeric) && chars.peek().is_some_and(|c| c.is_alphanumeric());
                    if inside || !(MARKS.contains(&c) || "…。，？！、".contains(c)) {
                        out.extend(c.to_lowercase());
                    }
                }
                out
            }
        }
    }
}

/// Joins words the way the model marks them: `join` words (and line breaks) take no space before.
pub fn join<'a>(words: impl IntoIterator<Item = (&'a str, bool)>) -> String {
    let mut out = String::new();
    for (word, joined) in words {
        if !joined && !out.is_empty() && !out.ends_with('\n') {
            out.push(' ');
        }
        out.push_str(word);
    }
    out.trim().to_owned()
}

/// Whether two words differ only in capitals and marks.
pub fn same(a: &str, b: &str) -> bool {
    let bare = |w: &str| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    bare(a) == bare(b)
}

/// Adds `more` after `out`, with a space between them where the writing uses one.
pub fn append(out: &mut String, more: &str) {
    if more.is_empty() {
        return;
    }
    if more.starts_with(BULLET) && !out.is_empty() && !out.ends_with(['\n', SCRATCH, CLEAR]) {
        out.truncate(out.trim_end().len());
        out.push('\n');
    } else if more.starts_with(['?', '!']) {
        // Said after the sentence was written.
        out.truncate(out.trim_end().trim_end_matches(MARKS).len());
        return out.push_str(more);
    }
    if out.chars().next_back().is_some_and(|c| !c.is_whitespace() && !unspaced(c)) && !more.starts_with(char::is_whitespace) {
        out.push(' ');
    }
    out.push_str(more);
}

/// Chinese, Japanese, Thai, Lao, Burmese and Khmer don't put spaces between sentences.
fn unspaced(c: char) -> bool {
    matches!(c, '\u{0E00}'..='\u{0EFF}' | '\u{1000}'..='\u{109F}' | '\u{1780}'..='\u{17FF}' | '\u{3000}'..='\u{30FF}' | '\u{3400}'..='\u{9FFF}' | '\u{FF00}'..='\u{FFEF}')
}

/// What to do at the cursor: press Backspace so many times, then type.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edit {
    pub erase: usize,
    /// So many sentences from before this dictation go too, once `erase` is done.
    pub scratch: usize,
    pub text: String,
    /// `text` is where the dictation starts.
    pub first: bool,
}

/// Stands for a spoken "scratch that" until it is known what comes before it.
const SCRATCH: char = '\u{8}';
/// Stands for a spoken "new paragraph".
const PARAGRAPH: char = '\u{2029}';
/// Stands for a spoken "scratch everything".
const CLEAR: char = '\u{18}';
const BULLET: char = '•';
/// "Undo that" and "delete that": a `SCRATCH` that is more often meant literally.
const UNDO: char = '\u{1A}';

/// Takes out the sentence before each `SCRATCH`, and counts those that had none. And everything before a `CLEAR`.
fn scratch(text: &str) -> (String, usize) {
    let (mut out, mut unmet) = (String::new(), 0);
    for (i, part) in text.split_inclusive([SCRATCH, CLEAR]).enumerate() {
        let said = part.trim_end_matches([SCRATCH, CLEAR]);
        append(&mut out, if i > 0 { said.trim_start_matches(' ') } else { said });
        if part.ends_with(SCRATCH) {
            unmet += usize::from(out.trim().is_empty());
            out.truncate(last_sentence(&out));
        } else if part.ends_with(CLEAR) {
            out.clear();
        }
    }
    (out, unmet)
}

/// Where the last sentence of `text` starts, with the space before it.
pub fn last_sentence(text: &str) -> usize {
    const SHORT: [&str; 8] = ["Mr.", "Mrs.", "Ms.", "Dr.", "St.", "vs.", "e.g.", "i.e."];
    let body = text.trim_end();
    let starts = |(i, c): (usize, char)| match c {
        '\n' => Some(i + 1),
        ' ' if body[..i].ends_with(['.', '!', '?', '…']) && !SHORT.iter().any(|s| body[..i].ends_with(s)) => Some(i),
        _ => None,
    };
    body.char_indices().rev().find_map(starts).unwrap_or(0)
}

/// How a dictation has to begin and end to suit the text around the cursor.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fit {
    /// It needs a space before it.
    space: bool,
    /// It is in the middle of a sentence.
    small: bool,
    /// The sentence goes on after it.
    goes_on: bool,
    /// A space or a mark follows already.
    followed: bool,
    /// The sentence before it is finished, but its full stop was left out.
    unstopped: bool,
}

impl Fit {
    pub fn new(before: &str, after: &str) -> Self {
        let line = before.rsplit('\n').next().unwrap_or_default();
        // In an empty field, `after` may be its grey hint.
        let Some(last) = line.chars().next_back() else { return Self::default() };
        let so_far = line.trim_end();
        let next = after.split('\n').next().unwrap_or_default();
        Self {
            space: !unspaced(last) && (last.is_alphanumeric() || ".,;:!?)]…”".contains(last)),
            small: so_far.ends_with(|c: char| c.is_alphanumeric() || ",;(–—".contains(c)),
            goes_on: next.trim_start().starts_with(|c: char| c.is_lowercase() || ",;:.)".contains(c)),
            followed: next.starts_with(|c: char| c.is_whitespace() || ",;:.!?)".contains(c)),
            unstopped: false,
        }
    }

    /// Goes on right after a sentence without its full stop: "See you" becomes "See you. Bye".
    pub fn stopping(self) -> Self {
        Self { unstopped: true, space: false, small: false, ..self }
    }

    /// `may`: the first word has its capital only from its place.
    pub fn first(self, text: &str, may: bool) -> String {
        let mut out = String::with_capacity(text.len() + 2);
        if self.unstopped && text.starts_with(char::is_alphanumeric) {
            out.push_str(". ");
        }
        if self.space && text.starts_with(char::is_alphanumeric) {
            out.push(' ');
        }
        let mut chars = text.chars();
        match chars.next().filter(|_| self.small && may) {
            Some(c) => out.extend(c.to_lowercase().chain(chars)),
            None => out.push_str(text),
        }
        out
    }

    /// The same for a correction of the first word: the space is there already.
    pub fn again(self, text: &str, may: bool) -> String {
        Self { space: false, unstopped: false, ..self }.first(text, may)
    }

    /// Whether the full stop at the end of `text` has to go.
    pub fn drops_stop(self, text: &str) -> bool {
        self.goes_on && text.ends_with('.') && !text.ends_with("..")
    }

    /// Whether a space comes after it. `wanted`: the user likes one there.
    pub fn ends_with_space(self, wanted: bool) -> bool {
        !self.followed && (wanted || self.goes_on)
    }
}

/// How often to press Backspace, so that `sentence` goes. None when something else is there.
pub fn erase_to(before: &str, sentence: &str) -> Option<usize> {
    let sentence = sentence.trim().trim_end_matches('.');
    let end = before.trim_end().trim_end_matches('.');
    let start = end.char_indices().rev().nth(sentence.chars().count().checked_sub(1)?)?.0;
    let whole = |key: &str| key.chars().all(erasable) || key.starts_with(emoji) || key.contains(KEYCAP);
    let same = end[start..].to_lowercase() == sentence.to_lowercase() && !end[..start].ends_with(char::is_alphanumeric);
    (same && keys(&before[start..]).all(whole)).then(|| keys(&before[start..]).count())
}

/// Keeps track of what one dictation has typed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Typed {
    /// With all its punctuation. On screen it is in `style`.
    all: String,
    style: Style,
    /// Up to here it is final and stays as it is.
    done: usize,
    /// Something was said that isn't there any more.
    pub scratched: bool,
    /// The last guess that would have deleted too much to follow at once.
    doubt: String,
}

/// Deleting more than this is easy to see, a key press takes 5 ms. So it isn't done for a comma, and never on one guess.
const FAR: usize = 30;
/// What may be deleted for every guess: about the last two words.
const NEAR: usize = 12;

impl Typed {
    pub fn new(style: Style) -> Self {
        Self { style, ..Self::default() }
    }

    /// The unfinished sentence so far, replacing the last one.
    pub fn words(&mut self, open: &str) -> Edit {
        let mut next = self.all[..self.done].to_owned();
        append(&mut next, open);
        // Fewer words than before means doubt, not a correction. And what may have to be deleted
        // again must be one character to every app.
        if self.all.starts_with(&next) || !next[self.done..].chars().all(erasable) {
            return Edit::default();
        }
        // The guess may change its mind about a word it heard long ago, and then again. That waits for the end of the
        // sentence, and here only what comes after is of interest.
        let near = self.follow(&next[self.done..]);
        if self.all.starts_with(&near) {
            self.doubt.clear();
            return Edit::default();
        }
        if self.deletes(&near) <= NEAR {
            self.doubt.clear();
            return self.change(near);
        }
        // Too different to follow: it has to be heard twice.
        let again = common(&self.doubt, &near) > common(&self.all, &near);
        self.doubt = if again { String::new() } else { near.clone() };
        if again { self.change(near) } else { Edit::default() }
    }

    /// What is there, changed to `open` as far as that deletes little, and with its new words.
    fn follow(&self, open: &str) -> String {
        let (old, new): (Vec<_>, Vec<_>) = (self.all[self.done..].split(' ').collect(), open.split(' ').collect());
        let mut best = self.all[..self.done].to_owned() + open;
        for (i, j) in in_both(&old, &new) {
            // With this word as it is now, or as it was.
            for own in [0, 1] {
                if self.deletes(&best) <= NEAR {
                    return best;
                }
                let words: Vec<_> = old[..i + own].iter().chain(&new[j + own..]).copied().collect();
                best = self.all[..self.done].to_owned() + &words.join(" ");
            }
        }
        best
    }

    fn deletes(&self, next: &str) -> usize {
        let (all, next) = (self.style.write(&self.all), self.style.write(next));
        all[common(&all, &next)..].chars().count()
    }

    /// `next`, but without a comma or a capital that would delete a lot.
    fn spared(&self, next: String) -> String {
        if self.deletes(&next) <= FAR {
            return next;
        }
        let (old, new): (Vec<_>, Vec<_>) = (self.all.split(' ').collect(), next.split(' ').collect());
        // Where a sentence ends has to be right.
        let ends = |word: &str| word.ends_with(['.', '!', '?']);
        let same = old.iter().zip(&new).take_while(|(a, b)| bare(a) == bare(b) && ends(a) == ends(b)).count();
        // The end of what is there is near enough to be right.
        let far = (0..=same).rev().find(|&i| old[i..].iter().map(|w| w.chars().count() + 1).sum::<usize>() > FAR).unwrap_or(0);
        let spared = old[..far].iter().chain(&new[far..]).copied().collect::<Vec<_>>().join(" ");
        if self.deletes(&spared) + NEAR < self.deletes(&next) { spared } else { next }
    }

    /// The next finished sentence, in place of its unfinished words. The start of the one after it
    /// may be there already, and stays.
    pub fn sentence(&mut self, sentence: &str) -> Edit {
        let mut next = self.all[..self.done].to_owned();
        append(&mut next, sentence);
        if next.contains([SCRATCH, CLEAR]) {
            return self.settle(&next);
        }
        let next = self.spared(next);
        self.done = next.len();
        if self.all.strip_prefix(&next).is_some_and(|after| after.starts_with(' ') || next.ends_with(unspaced)) {
            return Edit::default();
        }
        self.change(next)
    }

    /// The end of the dictation, in place of all unfinished words.
    pub fn finish(&mut self, rest: &str) -> Edit {
        let mut next = self.all[..self.done].to_owned();
        append(&mut next, rest);
        self.settle(&next)
    }

    pub fn into_text(self) -> String {
        self.all
    }

    /// `next` is final.
    fn settle(&mut self, next: &str) -> Edit {
        let commanded = next.contains([SCRATCH, CLEAR]);
        self.scratched |= commanded;
        let (next, scratch) = scratch(next);
        let next = if commanded { next } else { self.spared(next) };
        self.done = next.len();
        if scratch == 0 {
            return self.change(next);
        }
        // What is here stands between the cursor and what has to go.
        let erase = keys(&self.style.write(&std::mem::take(&mut self.all))).count();
        Edit { erase, scratch, ..self.change(next) }
    }

    fn change(&mut self, next: String) -> Edit {
        let (old, new) = (self.style.write(&self.all), self.style.write(&next));
        self.all = next;
        let mut same = common(&old, &new);
        // The first word goes as one: whether it keeps its capital depends on all of it, "Man" or "Manchester".
        let first = |s: &str| s.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(s.len());
        if same < first(&old).max(first(&new)) {
            same = 0;
        }
        let edit = Edit { erase: keys(&old[same..]).count(), scratch: 0, text: new[same..].to_owned(), first: same == 0 };
        if edit.erase == 0 && edit.text.is_empty() { Edit::default() } else { edit }
    }
}

fn bare(word: &str) -> String {
    word.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Where the words are that `old` and `new` have in common, in order.
fn in_both(old: &[&str], new: &[&str]) -> Vec<(usize, usize)> {
    let (old, new): (Vec<_>, Vec<_>) = (old.iter().map(|w| bare(w)).collect(), new.iter().map(|w| bare(w)).collect());
    // How many there are from here on.
    let mut left = vec![vec![0; new.len() + 1]; old.len() + 1];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            left[i][j] = if old[i] == new[j] { left[i + 1][j + 1] + 1 } else { left[i + 1][j].max(left[i][j + 1]) };
        }
    }
    let (mut i, mut j, mut both) = (0, 0, Vec::new());
    while i < old.len() && j < new.len() {
        if old[i] == new[j] {
            both.push((i, j));
            (i, j) = (i + 1, j + 1);
        } else if left[i + 1][j] >= left[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    both
}

/// How many bytes `a` and `b` start with in common, in whole characters.
fn common(a: &str, b: &str) -> usize {
    keys(a).zip(keys(b)).take_while(|(x, y)| x == y).map(|(x, _)| x.len()).sum()
}

const KEYCAP: char = '\u{20E3}';

fn emoji(c: char) -> bool {
    matches!(c, '\u{2190}'..='\u{2BFF}' | '\u{1F000}'..='\u{1FAFF}')
}

/// `text`, cut into what one Backspace deletes: a character, or an emoji with all it is made of. A thumb and its colour
/// are two characters, and a family is seven.
pub fn keys(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        let flag = |c: char| matches!(c, '\u{1F1E6}'..='\u{1F1FF}');
        let style = |c: char| matches!(c, '\u{FE0E}' | '\u{FE0F}' | KEYCAP | '\u{1F3FB}'..='\u{1F3FF}' | '\u{E0020}'..='\u{E007F}');
        let mut chars = rest.chars().peekable();
        let first = chars.next()?;
        let mut end = first.len_utf8();
        if flag(first) {
            end += chars.next_if(|&c| flag(c)).map_or(0, char::len_utf8);
        } else if emoji(first) || chars.peek().is_some_and(|&c| matches!(c, '\u{FE0F}' | KEYCAP)) {
            let mut joined = false;
            while let Some(c) = chars.next_if(|&c| style(c) || c == '\u{200D}' || (joined && emoji(c))) {
                joined = c == '\u{200D}';
                end += c.len_utf8();
            }
        }
        let (key, after) = rest.split_at(end);
        rest = after;
        Some(key)
    })
}

/// Whether Backspace deletes exactly this. Where marks join onto letters, as in Hindi or Thai, apps
/// disagree.
fn erasable(c: char) -> bool {
    matches!(c, ' '..='~' | '\u{A0}'..='\u{2FF}' | '\u{370}'..='\u{482}' | '\u{48A}'..='\u{556}' | '\u{561}'..='\u{587}'
        | '\u{5D0}'..='\u{5EA}' | '\u{10D0}'..='\u{10FF}' | '\u{1E00}'..='\u{1FFF}' | '\u{2010}'..='\u{2027}' | '\u{20A0}'..='\u{20BF}'
        | '\u{3000}'..='\u{3029}' | '\u{3041}'..='\u{3096}' | '\u{30A0}'..='\u{30FF}' | '\u{3400}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7A3}'
        | '\u{FF00}'..='\u{FF9D}')
}

/// Without the end mark that the model puts after every guess.
pub fn unended(guess: &str) -> &str {
    guess.trim_end_matches(['.', ',', '?', '!', '…', '。', '，', '？', '！'])
}

/// A guess without its newest word, unless the guess `before` had that too: the user may be in the middle of it.
pub fn whole<'a>(before: &str, now: &'a str) -> &'a str {
    let newest = now.split(' ').count() - 1;
    if now.ends_with(unspaced) || before.split(' ').nth(newest).is_some_and(|w| bare(w) == bare(now.rsplit(' ').next().unwrap_or_default())) {
        return now;
    }
    unended(now.rsplit_once(' ').map_or("", |(start, _)| start))
}

/// The start of an unfinished sentence that two guesses in a row agree on, in whole words. The
/// newest word is often wrong at first, and always followed by a made-up full stop.
pub fn settled<'a>(before: &str, now: &'a str) -> &'a str {
    let (before, now) = (unended(before), unended(now));
    let same = common(before, now);
    let whole = |s: &str| s[same..].chars().next().is_none_or(|c| c == ' ');
    if (whole(before) && whole(now)) || now[..same].chars().next_back().is_some_and(unspaced) {
        return now[..same].trim_end();
    }
    now[..same].rfind(' ').map_or("", |i| &now[..i])
}

/// Sounds people make while thinking. None of them is a word in its language.
fn fillers(language: &str) -> &'static [&'static str] {
    match language.split(['-', '_']).next().unwrap_or_default() {
        "en" => &["um", "umm", "uh", "uhh", "uhm", "erm"],
        "fr" => &["euh", "heu"],
        "de" => &["äh", "ähm", "öhm"],
        "ru" => &["эм", "ээ", "эээ"],
        _ => &[],
    }
}

/// Leaves out thinking sounds, with the commas around them.
pub fn drop_fillers(text: &str, language: &str) -> String {
    let fillers = fillers(language);
    let mut out = String::with_capacity(text.len());
    let mut capital = false;
    for (i, word) in text.split(' ').enumerate() {
        let core = word.trim_matches(|c: char| !c.is_alphanumeric());
        if fillers.contains(&core.to_lowercase().as_str()) {
            let end = word.trim_end_matches(',').chars().next_back().filter(|c| matches!(c, '.' | '!' | '?'));
            // "I, um, think" is "I think"; "That's it, um." still ends in a full stop.
            if out.ends_with(',') {
                out.pop();
            }
            match end {
                Some(end) if out.ends_with(char::is_alphanumeric) => out.push(end),
                _ => capital |= core.starts_with(char::is_uppercase) && (out.is_empty() || out.ends_with(['.', '!', '?', '\n'])),
            }
            continue;
        }
        if i > 0 && !out.is_empty() {
            out.push(' ');
        }
        if std::mem::take(&mut capital) { out.push_str(&capitalised(word)) } else { out.push_str(word) }
    }
    out
}

pub fn capitalised(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

/// Leaves out words said twice while thinking: "the the budget", "I, I think", "we we're". Only those that nobody
/// repeats on purpose, unlike "very very" or "had had".
pub fn drop_repeats(text: &str, language: &str) -> String {
    const NEVER_TWICE: [&str; 23] = [
        "a", "an", "and", "because", "but", "for", "he", "i", "if", "its", "my", "of", "or", "our", "she", "the", "their", "they", "to",
        "we", "with", "your", "from",
    ];
    // Right in "what it is is a problem", and a slip everywhere else.
    const RARELY_TWICE: [&str; 3] = ["is", "was", "are"];
    const ASKS: [&str; 10] = ["what", "whatever", "who", "where", "when", "why", "how", "all", "way", "as"];
    let asked = |out: &[String]| {
        let clause = out.iter().rev().skip(1).take(7).take_while(|w| !w.ends_with(['.', '!', '?', ';', ':']));
        clause.into_iter().any(|w| ASKS.contains(&bare(w).as_str()))
    };
    if language.split(['-', '_']).next() != Some("en") {
        return text.to_owned();
    }
    let mut out: Vec<String> = Vec::new();
    for word in text.split(' ') {
        let said = word.to_lowercase();
        // "We're" after "we" is the same word again.
        let core = said.split(|c: char| !c.is_alphanumeric()).next().unwrap_or_default();
        let slip = NEVER_TWICE.contains(&core) || (RARELY_TWICE.contains(&core) && !asked(&out));
        if let Some(last) = out.last_mut()
            && slip
            && last.trim_end_matches(',').to_lowercase() == core
        {
            *last = if last.starts_with(char::is_uppercase) { capitalised(word) } else { word.to_owned() };
            continue;
        }
        out.push(word.to_owned());
    }
    out.join(" ")
}

const MARKS: [char; 6] = ['.', ',', '!', '?', ';', ':'];

/// What the user can say, for Settings.
pub const COMMANDS: [(&str, &str); 8] = [
    ("New line", "Starts a new line"),
    ("New paragraph", "Leaves an empty line"),
    ("Bullet point", "Starts an item of a list"),
    ("All caps", "Writes the next WORD like this"),
    ("Question mark", "When Yono didn't write it by itself"),
    ("Exclamation mark", "When Yono didn't write it by itself"),
    ("Scratch that", "Deletes the last sentence. \u{201c}Undo that\u{201d} does too"),
    ("Scratch everything", "Deletes the whole dictation"),
];

/// The command that `text` starts with, and what comes after it. "Scratch, that" is one too: it is written so when it is
/// said over and over.
fn command(text: &str) -> Option<(char, &str)> {
    const SPOKEN: [(&str, &str, char); 10] = [
        ("new", "paragraph", PARAGRAPH),
        ("new", "line", '\n'),
        ("bullet", "point", BULLET),
        ("question", "mark", '?'),
        ("exclamation", "mark", '!'),
        ("exclamation", "point", '!'),
        ("scratch", "that", SCRATCH),
        ("undo", "that", UNDO),
        ("delete", "that", UNDO),
        ("scratch", "everything", CLEAR),
    ];
    let word = |text: &str, word: &str| text.get(..word.len()).is_some_and(|w| w.eq_ignore_ascii_case(word));
    SPOKEN.iter().find_map(|&(one, two, mark)| {
        let rest = text.get(one.len()..).filter(|_| word(text, one))?;
        let rest = rest.strip_prefix(' ').or_else(|| rest.strip_prefix(", ").filter(|_| mark == SCRATCH))?;
        let after = rest.get(two.len()..).filter(|_| word(rest, two))?;
        (!after.starts_with(|c: char| c.is_alphanumeric() || "'\u{2019}-".contains(c))).then_some((mark, after))
    })
}

/// Whether `text` is a command and nothing else, and then what it needs around it.
pub fn is_command(text: &str) -> Option<Command> {
    command(text).filter(|(_, after)| after.trim_end_matches(MARKS).is_empty()).map(|(mark, _)| Command(mark))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Command(char);

impl Command {
    /// "Bullet point milk" needs no pause after it.
    pub fn goes_on(self) -> bool {
        self.0 == BULLET
    }

    /// Whether it can't be meant literally right after `word`, though nothing sets it apart: "I want to scratch that" and
    /// "add a question mark" are no commands.
    pub fn follows(self, word: &str) -> bool {
        const DOING: [&str; 38] = [
            "to", "can", "could", "will", "would", "should", "shall", "must", "may", "might", "please", "just", "not", "never", "always",
            "i", "you", "we", "they", "who", "and", "or", "then", "let's", "lets", "don't", "didn't", "doesn't", "won't", "can't", "cannot",
            "couldn't", "wouldn't", "shouldn't", "i'll", "you'll", "we'll", "they'll",
        ];
        const NAMING: [&str; 18] =
            ["a", "an", "the", "this", "that", "with", "without", "no", "one", "another", "your", "my", "of", "big", "and", "or", "called", "extra"];
        let word = word.to_lowercase().replace('\u{2019}', "'");
        match self.0 {
            SCRATCH => !DOING.contains(&word.as_str()),
            '?' | '!' => !NAMING.contains(&word.as_str()),
            _ => false,
        }
    }

    /// Whether it ends before `after`, so that it isn't "new line of shoes" or "scratch that itch".
    fn ends(self, after: &str) -> bool {
        // Words that start a sentence, and never are what is scratched.
        const START: [&str; 14] = ["let's", "lets", "i", "i'm", "i'll", "we", "we'll", "we're", "you", "he", "she", "they", "it's", "actually"];
        if after.is_empty() || after.starts_with(MARKS) || self.goes_on() {
            return true;
        }
        let next = after.trim_start_matches(' ');
        let word = next.split([' ', ',', '.']).next().unwrap_or_default().to_lowercase().replace('\u{2019}', "'");
        let again = command(next).is_some_and(|(mark, after)| (self.0, mark) == (SCRATCH, SCRATCH) || Self(mark).ends(after));
        again || (matches!(self.0, SCRATCH | '?' | '!') && START.contains(&word.as_str()))
    }
}

/// "All caps urgent" becomes "URGENT", and "written in all caps" stays.
fn all_caps(text: &str) -> String {
    const BEFORE: [&str; 16] =
        ["in", "with", "using", "use", "no", "the", "of", "as", "for", "like", "write", "wrote", "written", "type", "typed", "not"];
    const AFTER: [&str; 24] = [
        "is", "are", "was", "makes", "looks", "and", "or", "but", "so", "please", "letters", "text", "title", "titles", "because", "if", "when",
        "for", "to", "in", "on", "at", "the", "a",
    ];
    let words: Vec<_> = text.split(' ').collect();
    let mut out: Vec<String> = Vec::with_capacity(words.len());
    let mut i = 0;
    while i < words.len() {
        let said = bare(words[i]) == "all" && words.get(i + 1).is_some_and(|w| bare(w) == "caps");
        let before = i.checked_sub(1).map(|i| bare(words[i])).unwrap_or_default();
        match words.get(i + 2).filter(|w| said && !BEFORE.contains(&before.as_str()) && !AFTER.contains(&bare(w).as_str())) {
            Some(next) => {
                out.push(next.to_uppercase());
                i += 3;
            }
            None => {
                out.push(words[i].to_owned());
                i += 1;
            }
        }
    }
    out.join(" ")
}

/// Turns what is spoken for the layout into that: `COMMANDS`. "Scratch that" becomes `SCRATCH`, which needs what comes
/// before it. Mostly only when it stands by itself: "we launched a new line of shoes" stays as it is. The model often
/// leaves out the punctuation around "scratch that", so there it is enough that it can't be about anything else.
pub fn commands(text: &str) -> String {
    let text = &all_caps(text);
    let mut out = String::with_capacity(text.len());
    let mut capital = false;
    // Right after a "scratch that" with nothing in between.
    let mut run = false;
    let mut rest = text.as_str();
    while let Some(c) = rest.chars().next() {
        let hit = command(rest).filter(|&(mark, after)| {
            let before = out.trim_end_matches(' ');
            let alone = before.is_empty() || before.ends_with(MARKS) || before.ends_with(['\n', SCRATCH, CLEAR]);
            let (apart, last) = (out.ends_with(' '), before.rsplit(' ').next().unwrap_or_default());
            let again = mark == SCRATCH && command(after.trim_start_matches(' ')).is_some_and(|(m, _)| m == SCRATCH);
            let begins = alone || (apart && (again || Command(mark).follows(last)));
            begins && (Command(mark).ends(after) || (run && mark == SCRATCH))
        });
        if let Some((mark, after)) = hit {
            out.truncate(out.trim_end_matches([' ', ',']).len());
            match mark {
                PARAGRAPH => out.push_str("\n\n"),
                BULLET => append(&mut out, "• "),
                '?' | '!' => {
                    append(&mut out, mark.encode_utf8(&mut [0; 4]));
                    out.push(' ');
                }
                UNDO => out.push(SCRATCH),
                _ => out.push(mark),
            }
            rest = after.trim_start_matches(|c| c == ' ' || MARKS.contains(&c));
            run = mark == SCRATCH && after.starts_with(' ');
            capital = true;
        } else {
            if std::mem::take(&mut capital) { out.extend(c.to_uppercase()) } else { out.push(c) }
            rest = &rest[c.len_utf8()..];
            run = false;
        }
    }
    if out.ends_with(['?', ' ']) && !out.ends_with("• ") {
        out.truncate(out.trim_end().len());
    }
    out
}

/// The model trails off when a take ends without a pause. People rarely mean that.
pub fn close(text: &str) -> String {
    match text.strip_suffix("...").or_else(|| text.strip_suffix('…')) {
        Some(start) if !start.trim().is_empty() => format!("{}.", start.trim_end_matches(['.', '…', ' ', ','])),
        _ => text.to_owned(),
    }
}

/// Applies every rule in one pass, whole words only, ignoring case. The longest match wins, and
/// replaced text is never replaced again.
pub fn replace(text: &str, rules: &[Replacement]) -> String {
    let mut rules: Vec<&Replacement> = rules.iter().filter(|r| !r.from.trim().is_empty()).collect();
    rules.sort_by_key(|r| std::cmp::Reverse(r.from.trim().chars().count()));
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut in_word = false;
    while let Some(c) = rest.chars().next() {
        let hit = (!in_word)
            .then(|| rules.iter().find_map(|r| Some((r, match_len(rest, r.from.trim())?))))
            .flatten();
        if let Some((rule, len)) = hit {
            out.push_str(rule.to.trim());
            rest = &rest[len..];
            in_word = false;
        } else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
            in_word = c.is_alphanumeric();
        }
    }
    out
}

/// Rules that write "GitHub" and "Claude Code" with the capitals the user gave them. Whether "Swift" is a name or
/// just quick, the model tells better.
pub fn spellings(words: &[String]) -> impl Iterator<Item = Replacement> {
    words.iter().filter(|w| w.chars().skip(1).any(char::is_uppercase)).map(|w| Replacement { from: w.clone(), to: w.clone() })
}

/// Bytes of `text` that `phrase` matches at its start, if a word ends there.
fn match_len(text: &str, phrase: &str) -> Option<usize> {
    let mut chars = text.char_indices();
    for p in phrase.chars() {
        let (_, c) = chars.next()?;
        if c != p && !c.to_lowercase().eq(p.to_lowercase()) {
            return None;
        }
    }
    match chars.next() {
        Some((_, c)) if c.is_alphanumeric() && phrase.ends_with(char::is_alphanumeric) => None,
        Some((i, _)) => Some(i),
        None => Some(text.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(pairs: &[(&str, &str)]) -> Vec<Replacement> {
        pairs.iter().map(|(f, t)| Replacement { from: (*f).into(), to: (*t).into() }).collect()
    }

    #[test]
    fn words_join_with_spaces_except_where_marked() {
        let words = [("Hello,", false), ("world.", false), ("\n\n", true), ("Next", false), ("one", false)];
        assert_eq!(join(words), "Hello, world.\n\nNext one");
    }

    #[test]
    fn replaces_whole_words_in_any_case() {
        let r = rules(&[("postger's", "Postgres"), ("tiny asr", "tinyasr")]);
        assert_eq!(replace("Check the Postger's replica. Tiny ASR did it.", &r), "Check the Postgres replica. tinyasr did it.");
    }

    #[test]
    fn leaves_parts_of_words_alone() {
        assert_eq!(replace("Category cat, concat", &rules(&[("cat", "dog")])), "Category dog, concat");
    }

    #[test]
    fn longest_rule_wins_and_nothing_is_replaced_twice() {
        let r = rules(&[("new", "old"), ("new york", "NYC new"), ("  ", "x")]);
        assert_eq!(replace("new york is new", &r), "NYC new is old");
    }

    #[test]
    fn my_words_keep_their_capitals() {
        let words = ["GitHub", "tinyasr", "Claude Code", "Swift"].map(str::to_owned);
        let rules: Vec<_> = spellings(&words).collect();
        assert_eq!(replace("Tinyasr is on github. Claude code's swift.", &rules), "Tinyasr is on GitHub. Claude Code's swift.");
    }

    #[test]
    fn handles_other_scripts() {
        assert_eq!(replace("Привет, МИР!", &rules(&[("мир", "Yono")])), "Привет, Yono!");
    }

    #[test]
    fn sentences_join_with_a_space_where_the_writing_has_one() {
        let mut out = String::new();
        for s in ["One.", "Two.\n", "Three."] {
            append(&mut out, s);
        }
        assert_eq!(out, "One. Two.\nThree.");
        let mut out = String::from("你好。");
        append(&mut out, "再见。");
        assert_eq!(out, "你好。再见。");
    }

    #[test]
    fn fillers_go_with_their_commas() {
        for (said, meant) in [
            ("Um, I think so.", "I think so."),
            ("Um, we should go.", "We should go."),
            ("I, um, think so.", "I think so."),
            ("That's it, um.", "That's it."),
            ("Done. Uh, next one.", "Done. Next one."),
            ("Um.", ""),
            ("The umbrella, uh-huh.", "The umbrella, uh-huh."),
        ] {
            assert_eq!(drop_fillers(said, "en"), meant);
        }
        assert_eq!(drop_fillers("Wir treffen uns um acht.", "de"), "Wir treffen uns um acht.");
        assert_eq!(drop_fillers("Euh, je pense.", "fr"), "Je pense.");
    }

    #[test]
    fn spoken_line_breaks_need_to_stand_alone() {
        for (said, meant) in [
            ("Hi Sam. New line. thanks for coming.", "Hi Sam.\nThanks for coming."),
            ("Hi Sam, new paragraph, thanks.", "Hi Sam\n\nThanks."),
            ("New line.", "\n"),
            ("We launched a new line of shoes.", "We launched a new line of shoes."),
            ("We launched a new line.", "We launched a new line."),
            ("New line items are here.", "New line items are here."),
            ("Привет. New line. Да.", "Привет.\nДа."),
        ] {
            assert_eq!(commands(said), meant);
        }
    }

    #[test]
    fn lists_marks_and_capitals_can_be_spoken() {
        for (said, meant) in [
            ("Buy these. Bullet point milk. Bullet point, eggs. Bullet point. Bread.", "Buy these.\n• Milk.\n• Eggs.\n• Bread."),
            ("Bullet point milk.", "• Milk."),
            ("The bullet point is wrong. Two bullet points.", "The bullet point is wrong. Two bullet points."),
            ("Are you coming question mark. I am.", "Are you coming? I am."),
            ("Are you coming. Question mark.", "Are you coming?"),
            ("Great exclamation mark", "Great!"),
            ("Well done, exclamation point let's go.", "Well done! Let's go."),
            ("Add a question mark. The question mark is gone.", "Add a question mark. The question mark is gone."),
            ("This one is all caps urgent, all caps. Now.", "This one is URGENT, NOW."),
            ("It was in all caps. All caps is loud. They said all caps.", "It was in all caps. All caps is loud. They said all caps."),
        ] {
            assert_eq!(commands(said), meant, "{said}");
        }
        for (said, meant) in [
            ("One. Two. Undo that. Three.", "One. Three."),
            ("One. Two, delete that, three.", "One. Three."),
            ("One. Two. Scratch everything. Three.", "Three."),
            ("One. Can you undo that. Please delete that. Undo that change.", "One. Can you undo that. Please delete that. Undo that change."),
            ("List. Bullet point one. Bullet point two. Scratch that. Bullet point three.", "List.\n• One.\n• Three."),
        ] {
            assert_eq!(scratch(&commands(said)).0, meant, "{said}");
        }
        assert!(COMMANDS.iter().flat_map(|(said, _)| said.split(", ")).all(|c| c == "All caps" || is_command(c).is_some()));
        // One sentence at a time, as they are typed.
        let (mut typed, mut screen) = (Typed::default(), String::new());
        for said in ["Buy these.", "Bullet point milk.", "Bullet point.", "Eggs.", "Are you coming.", "Question mark.", "Bullet point bread."] {
            apply(&mut screen, &typed.sentence(&commands(said)));
        }
        assert_eq!(screen, "Buy these.\n• Milk.\n• Eggs. Are you coming?\n• Bread.");
        apply(&mut screen, &typed.finish(&commands("Scratch everything.")));
        assert_eq!(screen, "");
    }

    #[test]
    fn words_said_twice_by_accident_go() {
        for (said, meant) in [
            ("Check the the budget before we we send it.", "Check the budget before we send it."),
            ("The the budget. I, I think we we're done.", "The budget. I think we're done."),
            ("I think the fix is is good. This is, is better. They are are here, and it was was fine.", "I think the fix is good. This is better. They are here, and it was fine."),
            ("What it is is a problem. All this was was a test. How is it? It is is late.", "What it is is a problem. All this was was a test. How is it? It is late."),
            ("It was very very good that that had had an end.", "It was very very good that that had had an end."),
            ("Give it to me. Me too, to be fair. It has the. The end.", "Give it to me. Me too, to be fair. It has the. The end."),
        ] {
            assert_eq!(drop_repeats(said, "en"), meant);
        }
        assert_eq!(drop_repeats("a a", "pl"), "a a");
    }

    #[test]
    fn scratch_that_takes_the_sentence_before_it() {
        for (said, meant, unmet) in [
            ("One. Two. Scratch that. Three.", "One. Three.", 0),
            ("Meet on Friday, scratch that, meet on Monday.", "Meet on Monday.", 0),
            ("One. Two. Scratch that. Scratch that. Three.", "Three.", 0),
            ("Hi Sam. New line. Ask Dr. Who at 3.5. Scratch that.", "Hi Sam.\n", 0),
            ("Scratch that. Three.", "Three.", 1),
            ("One. Scratch that. Scratch that.", "", 1),
            ("Don't scratch that itch.", "Don't scratch that itch.", 0),
            // Without the punctuation, as the large model likes to write it.
            ("Wow. Cool. If scratch that scratch that.", "Wow.", 0),
            ("One. Two. If scratch that, scratch, that, scratch that...", "", 0),
            ("One. Two. Scratch that scratch that three.", "Three.", 0),
            ("Meet on Friday scratch that.", "", 0),
            ("One. Meet on Friday scratch that let's meet on Monday.", "One. Let's meet on Monday.", 0),
            ("Hi Sam. I am impressed. Scratch that new paragraph. Okay.", "Hi Sam.\n\nOkay.", 0),
            ("I scratch that scratch that.", "", 1),
            ("The cat wants to scratch that. Please don\u{2019}t scratch that.", "The cat wants to scratch that. Please don\u{2019}t scratch that.", 0),
            ("Take it off, then scratch that off the list. Scratch that idea.", "Take it off, then scratch that off the list. Scratch that idea.", 0),
            ("Scratch that new line of shoes.", "Scratch that new line of shoes.", 0),
            ("The scratch that's there. A scratch, that is.", "The scratch that's there. A scratch, that is.", 0),
        ] {
            assert_eq!(scratch(&commands(said)), (meant.to_owned(), unmet), "{said}");
        }
    }

    #[test]
    fn scratched_words_are_deleted_where_they_were_typed() {
        let (mut typed, mut screen) = (Typed::default(), String::new());
        apply(&mut screen, &typed.sentence("One."));
        apply(&mut screen, &typed.sentence("Two."));
        apply(&mut screen, &typed.words("Scratch that. And"));
        apply(&mut screen, &typed.sentence(&commands("Scratch that.")));
        assert_eq!(screen, "One.");
        apply(&mut screen, &typed.finish("And three."));
        assert_eq!(screen, "One. And three.");
        // Nothing of this dictation is left between the cursor and the one before.
        let mut typed = Typed::default();
        typed.words("Scratch");
        assert_eq!(typed.finish(&commands("Scratch that. So")), Edit { erase: 7, scratch: 1, text: "So".into(), first: true });
    }

    #[test]
    fn scratched_emoji_take_nothing_else_along() {
        let (mut typed, mut screen) = (Typed::default(), "Mine. ".to_owned());
        apply(&mut screen, &typed.sentence("One 👨‍👩‍👧."));
        apply(&mut screen, &typed.sentence("Love ❤️👍🏽🇫🇷."));
        apply(&mut screen, &typed.sentence(&commands("Scratch that.")));
        assert_eq!(screen, "Mine. One 👨‍👩‍👧.");
        apply(&mut screen, &typed.sentence(&commands("Scratch that.")));
        assert_eq!(screen, "Mine. ");
    }

    #[test]
    fn a_sentence_is_deleted_only_where_it_is() {
        assert_eq!(erase_to("One. Two three. ", "Two three."), Some(11));
        assert_eq!(erase_to("I said two three", "Two three."), Some(9));
        for before in ["One. Two three. And", "", "Antwo three."] {
            assert_eq!(erase_to(before, "Two three."), None, "{before}");
        }
        assert_eq!(erase_to("One.", ""), None);
        assert_eq!(erase_to("One. Nice ❤️👍🏽. ", "Nice ❤️👍🏽."), Some(9));
        assert_eq!(erase_to("One. Step 1️⃣ 🇫🇷", "Step 1️⃣ 🇫🇷."), Some(8));
    }

    #[test]
    fn a_dictation_fits_the_text_around_it() {
        for (before, after, said, meant) in [
            ("", "type a message", "The end.", "The end. "),
            ("One. ", "", "The end.", "The end. "),
            ("One.", "", "The end.", " The end. "),
            ("I think", "", "The end.", " the end. "),
            ("I think ", "it works.", "The end.", "the end "),
            ("I think", " it works.", "The end.", " the end"),
            ("Yes, (", ") he said", "The end.", "the end"),
            ("Hi Sam,\n", "\nbest", "The end.", "The end. "),
            ("~ % ", "", "The end.", "The end. "),
            ("你好", "", "再见。", "再见。 "),
        ] {
            let fit = Fit::new(before, after);
            let mut text = fit.first(said, true);
            if fit.drops_stop(said) {
                text.pop();
            }
            if fit.ends_with_space(true) {
                text.push(' ');
            }
            assert_eq!(text, meant, "{before}|{after}");
        }
        assert_eq!(Fit::new("I think", "").first("Monday", false), " Monday");
    }

    #[test]
    fn a_take_cut_short_ends_with_a_full_stop() {
        assert_eq!(close("It's working, yeah..."), "It's working, yeah.");
        assert_eq!(close("Well… maybe."), "Well… maybe.");
        assert_eq!(close("..."), "...");
    }

    fn apply(screen: &mut String, edit: &Edit) {
        for _ in 0..edit.erase {
            screen.truncate(screen.len() - keys(screen).last().map_or(0, str::len));
        }
        screen.push_str(&edit.text);
    }

    #[test]
    fn typed_words_are_corrected_and_finished_sentences_stay() {
        let (mut typed, mut screen) = (Typed::default(), String::new());
        for (open, erase) in [("can you move", 0), ("can you", 0), ("can you move the reveal", 0), ("can you move the review", 3)] {
            let edit = typed.words(open);
            assert_eq!(edit.erase, erase, "{open}");
            apply(&mut screen, &edit);
        }
        apply(&mut screen, &typed.sentence("Can you move the review?"));
        apply(&mut screen, &typed.words("I will"));
        assert_eq!(screen, "Can you move the review? I will");
        // The next sentence is on its way before this one is finished.
        apply(&mut screen, &typed.words("I will send it. And then"));
        assert_eq!(typed.sentence("I will send it."), Edit::default());
        apply(&mut screen, &typed.words("And then we"));
        assert_eq!(screen, "Can you move the review? I will send it. And then we");
        // Nothing came of it: only the open words go.
        apply(&mut screen, &typed.finish(""));
        assert_eq!(screen, "Can you move the review? I will send it.");
        assert_eq!(typed.into_text(), screen);
    }

    #[test]
    fn a_long_sentence_is_not_typed_again_for_every_doubt() {
        let (mut typed, mut screen) = (Typed::default(), String::new());
        let long = "can you move the design review to Thursday afternoon";
        apply(&mut screen, &typed.words(long));
        // A comma near the start comes and goes.
        for open in ["can you, move the design review to Thursday afternoon please", "Can you move the design review to Thursday afternoon please send"] {
            let edit = typed.words(open);
            assert_eq!(edit.erase, 0, "{open}");
            apply(&mut screen, &edit);
        }
        assert_eq!(screen, format!("{long} please send"));
        // Another word waits for the end of the sentence, and what comes after it doesn't.
        apply(&mut screen, &typed.words("can we move the design review to Thursday afternoon please send it"));
        assert_eq!(screen, format!("{long} please send it"));
        // The last words follow every guess.
        apply(&mut screen, &typed.words("can we move the design review to Thursday afternoon please sent them now"));
        assert_eq!(screen, format!("{long} please sent them now"));
        let last = "Can we move the design review to Thursday afternoon, please?";
        apply(&mut screen, &typed.sentence(last));
        assert_eq!(screen, last);
        // Something else altogether has to be heard twice.
        apply(&mut screen, &typed.words("channel buttercup to punk"));
        assert_eq!(typed.words("Chin up, Playlist for you"), Edit::default());
        apply(&mut screen, &typed.words("Chin up, Playlist for you"));
        assert_eq!(screen, format!("{last} Chin up, Playlist for you"));
    }

    #[test]
    fn every_style_is_typed_and_scratched_alike() {
        let said = ["Hello there", "Hello there. See you at 3.5 or 5 p.m", "Hello there. See you at 3.5 or 5 p.m., Anna"];
        for (style, meant, left) in [
            (Style::Usual, "Hello there. See you at 3.5 or 5 p.m., Anna.", "Hello there."),
            (Style::Open, "Hello there. See you at 3.5 or 5 p.m., Anna", "Hello there"),
            (Style::Plain, "hello there see you at 3.5 or 5 p.m anna", "hello there"),
        ] {
            let (mut typed, mut screen) = (Typed::new(style), String::new());
            for open in said {
                apply(&mut screen, &typed.words(open));
            }
            apply(&mut screen, &typed.sentence("Hello there."));
            apply(&mut screen, &typed.sentence("See you at 3.5 or 5 p.m., Anna."));
            assert_eq!(screen, meant);
            assert_eq!(style.write(&typed.clone().into_text()), meant);
            apply(&mut screen, &typed.finish(&commands("Scratch that.")));
            assert_eq!(screen, left);
        }
        // Another sentence costs no key press: the full stop was only waiting.
        let mut typed = Typed::new(Style::Open);
        typed.sentence("One.");
        assert_eq!(typed.sentence("Two."), Edit { erase: 0, scratch: 0, text: ". Two".into(), first: false });
        for (text, open) in [("At 5 p.m.", "At 5 p.m."), ("Well...", "Well..."), ("Really?", "Really?"), ("Yes.\n", "Yes.\n"), ("", "")] {
            assert_eq!(Style::Open.write(text), open);
        }
        assert_eq!(Style::Plain.write("Git, Status!\n\nIt\u{2019}s 10:30."), "git status\n\nit\u{2019}s 10:30");
    }

    #[test]
    fn a_comma_far_back_is_not_worth_deleting_a_line() {
        let (mut typed, mut screen) = (Typed::default(), String::new());
        apply(&mut screen, &typed.words("then all of a sudden and then it broke apart and went off every which way cheap"));
        let edit = typed.sentence("Then, all of a sudden, and then it broke apart and went off every which way, cheap.");
        assert!(edit.erase <= FAR, "{edit:?}");
        apply(&mut screen, &edit);
        assert_eq!(screen, "then all of a sudden and then it broke apart and went off every which way, cheap.");
        // For the end of a sentence it is.
        let (mut typed, mut screen) = (Typed::default(), String::new());
        apply(&mut screen, &typed.words("That seemed very cool but then it was renamed to something else"));
        apply(&mut screen, &typed.sentence("That seemed very cool. But then it was renamed to something else."));
        assert_eq!(screen, "That seemed very cool. But then it was renamed to something else.");
        // And in a short one.
        let (mut typed, mut screen) = (Typed::default(), String::new());
        apply(&mut screen, &typed.words("no I can come"));
        apply(&mut screen, &typed.finish("No, I can come."));
        assert_eq!(screen, "No, I can come.");
    }

    #[test]
    fn the_newest_word_is_typed_once_it_is_whole() {
        assert_eq!(whole("", "This"), "");
        assert_eq!(whole("This is", "This is work"), "This is");
        assert_eq!(whole("This is work", "This is working"), "This is");
        assert_eq!(whole("This is working", "This is, Working"), "This is, Working");
        assert_eq!(whole("This is working", "This is working, so"), "This is working");
        assert_eq!(whole("", "你好"), "你好");
    }

    #[test]
    fn the_first_word_changes_as_one() {
        let mut typed = Typed::default();
        typed.words("Man");
        assert_eq!(typed.words("Manchester is"), Edit { erase: 3, scratch: 0, text: "Manchester is".into(), first: true });
        assert_eq!(typed.words("Manchester, is far"), Edit { erase: 3, scratch: 0, text: ", is far".into(), first: false });
    }

    #[test]
    fn scripts_with_joined_marks_wait_for_the_whole_sentence() {
        let mut typed = Typed::default();
        assert_eq!(typed.words("नमस्ते दुनिया"), Edit::default());
        assert_eq!(typed.sentence("नमस्ते दुनिया।").text, "नमस्ते दुनिया।");
    }

    #[test]
    fn a_word_settles_once_it_is_heard_twice() {
        for (before, now, sure) in [
            ("", "Hey!", ""),
            ("Hey!", "Hey, can you please?", ""),
            ("Hey, can you please?", "Hey, can you move to me?", "Hey, can you"),
            ("move the design?", "move the design reveal?", "move the design"),
            ("move the design reveal?", "move the design review to the?", "move the design"),
            ("Thursday after?", "Thursday afternoon?", "Thursday"),
            ("on Friday.", "on Friday.", "on Friday"),
            ("今天天气", "今天天气很好", "今天天气"),
        ] {
            assert_eq!(settled(before, now), sure, "{before} / {now}");
        }
    }
}
