//! From recognised words to the text that gets pasted.

use serde::{Deserialize, Serialize};

/// Writes `to` wherever the transcription says `from`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Replacement {
    pub from: String,
    pub to: String,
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

/// Adds `more` after `out`, with a space between them where the writing uses one.
pub fn append(out: &mut String, more: &str) {
    if more.is_empty() {
        return;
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

/// What to do at the cursor: delete so many characters before it, then type.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edit {
    pub erase: usize,
    pub text: String,
}

/// Keeps track of what one dictation has typed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Typed {
    all: String,
    /// Up to here it is final and stays as it is.
    done: usize,
}

impl Typed {
    /// The unfinished sentence so far, replacing the last one.
    pub fn words(&mut self, open: &str) -> Edit {
        let mut next = self.all[..self.done].to_owned();
        append(&mut next, open);
        // Fewer words than before means doubt, not a correction. And what may have to be deleted
        // again must be one character to every app.
        if self.all.starts_with(&next) || !next[self.done..].chars().all(erasable) {
            return Edit::default();
        }
        self.change(next)
    }

    /// The next finished sentence, in place of its unfinished words. The start of the one after it
    /// may be there already, and stays.
    pub fn sentence(&mut self, sentence: &str) -> Edit {
        let mut next = self.all[..self.done].to_owned();
        append(&mut next, sentence);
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
        self.done = next.len();
        self.change(next)
    }

    pub fn into_text(self) -> String {
        self.all
    }

    fn change(&mut self, next: String) -> Edit {
        let same = common(&self.all, &next);
        let edit = Edit { erase: self.all[same..].chars().count(), text: next[same..].to_owned() };
        self.all = next;
        edit
    }
}

/// How many bytes `a` and `b` start with in common, in whole characters.
fn common(a: &str, b: &str) -> usize {
    a.char_indices().zip(b.chars()).find(|((_, x), y)| x != y).map_or(a.len().min(b.len()), |((i, _), _)| i)
}

/// Whether Backspace deletes exactly this. Where marks join onto letters, as in Hindi or Thai, apps
/// disagree.
fn erasable(c: char) -> bool {
    matches!(c, ' '..='~' | '\u{A0}'..='\u{2FF}' | '\u{370}'..='\u{482}' | '\u{48A}'..='\u{556}' | '\u{561}'..='\u{587}'
        | '\u{5D0}'..='\u{5EA}' | '\u{10D0}'..='\u{10FF}' | '\u{1E00}'..='\u{1FFF}' | '\u{2010}'..='\u{2027}' | '\u{20A0}'..='\u{20BF}'
        | '\u{3000}'..='\u{3029}' | '\u{3041}'..='\u{3096}' | '\u{30A0}'..='\u{30FF}' | '\u{3400}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7A3}'
        | '\u{FF00}'..='\u{FF9D}')
}

/// The start of an unfinished sentence that two guesses in a row agree on, in whole words. The
/// newest word is often wrong at first, and always followed by a made-up full stop.
pub fn settled<'a>(before: &str, now: &'a str) -> &'a str {
    let open = |s: &str| s.trim_end_matches(['.', '?', '!', '…', '。', '？', '！']).len();
    let (before, now) = (&before[..open(before)], &now[..open(now)]);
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

fn capitalised(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

/// Turns a spoken "new line" or "new paragraph" into one. Only when it stands by itself between
/// punctuation: "we launched a new line of shoes" stays as it is.
pub fn line_breaks(text: &str) -> String {
    const SPOKEN: [(&str, &str); 2] = [("new paragraph", "\n\n"), ("new line", "\n")];
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let alone = matches!(out.trim_end_matches(' ').chars().next_back(), None | Some('.' | ',' | '!' | '?' | ';' | ':' | '\n'));
        let hit = alone
            .then(|| {
                SPOKEN.iter().find_map(|&(phrase, mark)| {
                    let after = rest.get(..phrase.len()).filter(|s| s.eq_ignore_ascii_case(phrase)).map(|_| &rest[phrase.len()..])?;
                    (after.is_empty() || after.starts_with(['.', ',', '!', '?', ';', ':'])).then_some((after, mark))
                })
            })
            .flatten();
        if let Some((after, mark)) = hit {
            out.truncate(out.trim_end_matches([' ', ',']).len());
            out.push_str(mark);
            rest = after.trim_start_matches(['.', ',', '!', '?', ';', ':', ' ']);
            if let Some(first) = rest.chars().next() {
                out.extend(first.to_uppercase());
                rest = &rest[first.len_utf8()..];
            }
        } else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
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
            assert_eq!(line_breaks(said), meant);
        }
    }

    #[test]
    fn a_take_cut_short_ends_with_a_full_stop() {
        assert_eq!(close("It's working, yeah..."), "It's working, yeah.");
        assert_eq!(close("Well… maybe."), "Well… maybe.");
        assert_eq!(close("..."), "...");
    }

    fn apply(screen: &mut String, edit: &Edit) {
        for _ in 0..edit.erase {
            screen.pop();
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
