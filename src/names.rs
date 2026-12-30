//! Names to listen for: the user's own words, and those in the window in front. The model is steered towards them; where
//! it still writes one the way it sounds, "super base", the name is put in its place.

use std::collections::HashMap;

use crate::dictionary;
use crate::screen::Seen;

/// Names taken from the screen, at most. More cost nothing noticeable, but hardly add any.
const FROM_SCREEN: usize = 300;
/// Candidates to choose them from.
const CANDIDATES: usize = 4000;
/// Consonants a name needs before going by its sound: fewer, and ordinary words sound the same.
const CONSONANTS: usize = 3;
/// The same for a name on the screen that was heard as several words, so that "but on" isn't "Button".
const CONSONANTS_APART: usize = 4;
/// A name may be heard as this many words.
const WINDOW: usize = 3;
/// What a sentence ends with.
const ENDS: [char; 5] = ['.', '!', '?', ':', '\n'];

#[derive(Default)]
pub struct Names {
    /// The user's words, then those from the screen.
    pub all: Vec<String>,
    /// Empty for languages whose spelling `sound` doesn't know.
    by_sound: HashMap<String, Name>,
}

struct Name {
    text: String,
    /// One of the user's own words.
    mine: bool,
    /// Long enough to be told from other words when it was heard as several.
    apart: bool,
}

impl Names {
    pub fn new(mine: &[String], seen: &Seen, models: &tinyasr::Models, language: &str) -> Self {
        let sources: Vec<(&str, f32)> = seen.iter().map(|(text, weight)| (text.as_str(), *weight)).collect();
        let mut found = models.context_phrases(language, &sources, CANDIDATES);
        found.retain(|w| is_name(w) && !mine.iter().any(|m| m.eq_ignore_ascii_case(w)));
        found.truncate(FROM_SCREEN);
        Self::from_lists(mine, &found, language)
    }

    fn from_lists(mine: &[String], found: &[String], language: &str) -> Self {
        let mut by_sound = HashMap::new();
        if language == "en" {
            // The user's own come first and stay.
            for (names, mine, apart) in [(mine, true, CONSONANTS), (found, false, CONSONANTS_APART)] {
                for name in names.iter().filter(|n| n.is_ascii()) {
                    let sound = sound(&letters(name));
                    let consonants = sound.chars().filter(|&c| c != VOWEL).count();
                    if consonants >= CONSONANTS {
                        by_sound.entry(sound).or_insert_with(|| Name { text: name.clone(), mine, apart: consonants >= apart });
                    }
                }
            }
        }
        Self { all: mine.iter().chain(found).cloned().collect(), by_sound }
    }

    /// Writes the names in `text` that were heard as other words.
    pub fn mend(&self, text: &str) -> String {
        if self.by_sound.is_empty() {
            return text.to_owned();
        }
        let words: Vec<&str> = text.split(' ').collect();
        let (mut out, mut i) = (Vec::with_capacity(words.len()), 0);
        while i < words.len() {
            let hit = (1..=WINDOW.min(words.len() - i)).rev().find_map(|n| Some((n, self.heard_as(&words[i..i + n], i > 0 && !words[i - 1].ends_with(ENDS))?)));
            let (n, word) = hit.unwrap_or_else(|| (1, words[i].to_owned()));
            out.push(word);
            i += n;
        }
        out.join(" ")
    }

    /// The name that `words` are, with the marks around them. `inside`: not the first of a sentence.
    fn heard_as(&self, words: &[&str], inside: bool) -> Option<String> {
        let (whole, name) = self.name_of(words, inside)?;
        // "Coolify a": the small word next to a name is the user's.
        let less = |part: &[&str]| self.name_of(part, true).is_some_and(|(_, other)| other.text == name.text);
        if words.len() > 1 && (less(&words[1..]) || less(&words[..words.len() - 1])) {
            return None;
        }
        let name = &name.text;
        if bare(&whole.core) == bare(name) {
            // Heard right. Its capitals matter only where they are part of the name.
            let own_capitals = name.chars().skip(1).any(char::is_uppercase) && !name.contains(' ');
            let joined = words.len() > 1 && !name.contains(' ');
            return (joined || own_capitals).then(|| whole.with(name));
        }
        Some(whole.with(name))
    }

    /// The name that `words` sound like, whether they are written like it or not.
    fn name_of<'w>(&self, words: &[&'w str], inside: bool) -> Option<(Said<'w>, &Name)> {
        let said = Said::new(words)?;
        let heard = letters(&said.core);
        let name = self.by_sound.get(&sound(&heard))?;
        let several = words.len() > 1;
        // "Set up" and "log in" are more often said than the button that is called so.
        if several && !name.mine && (!name.apart || ordinary(words) || dictionary::has(&bare(&name.text), false)) {
            return None;
        }
        if bare(&said.core) == bare(&name.text) {
            return Some((said, name));
        }
        let written = letters(&name.text);
        let digits = |s: &str| s.chars().filter(char::is_ascii_digit).collect::<String>();
        let (alike, may) = if several {
            // Any two words are in the dictionary, "super" and "base" too, so those have to come closer.
            (4, name.apart)
        } else {
            // With a capital inside a sentence, the model took it for a name as well: "Cubanites" isn't cubanite.
            (3, !dictionary::has(&bare(&said.core), !(inside && said.core.starts_with(char::is_uppercase))))
        };
        let close = digits(&said.core) == digits(&name.text) && distance(&heard, &written) * alike <= written.len();
        (may && close).then_some((said, name))
    }
}

/// Words that may be a name, and the marks around them.
struct Said<'w> {
    lead: &'w str,
    /// Without spaces.
    core: String,
    trail: &'w str,
}

impl<'w> Said<'w> {
    fn new(words: &[&'w str]) -> Option<Self> {
        let (&last, before) = words.split_last()?;
        // A mark or a line break between them: not one name.
        if before.iter().any(|w| !w.ends_with(char::is_alphanumeric)) || words.iter().any(|w| !w.contains(char::is_alphanumeric) || w.contains('\n')) {
            return None;
        }
        let first = words[0];
        let lead = &first[..first.find(char::is_alphanumeric)?];
        let mut core = last.trim_end_matches(|c: char| !c.is_alphanumeric());
        core = core.strip_suffix("'s").or_else(|| core.strip_suffix("\u{2019}s")).unwrap_or(core);
        Some(Self { lead, trail: &last[core.len()..], core: [before.concat().as_str(), core].concat() })
    }

    fn with(&self, name: &str) -> String {
        format!("{}{name}{}", self.lead, self.trail)
    }
}

fn bare(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase()
}

/// "Check out", "over time" and "every day": two words that belong together without being a name.
fn ordinary(words: &[&str]) -> bool {
    const LAST: [&str; 14] = ["up", "out", "in", "on", "off", "down", "over", "back", "day", "not", "time", "times", "through", "away"];
    let is = |word: Option<&&str>, list: &[&str]| word.is_some_and(|w| list.contains(&bare(w).as_str()));
    is(words.last(), &LAST) || is(words.first(), &["over", "every", "some", "any"])
}

/// "Traefik" and "GitHub", but neither "traffic" nor "WARNING".
fn is_name(word: &str) -> bool {
    word.contains(char::is_uppercase) && (word.contains(char::is_lowercase) || word.chars().filter(|c| c.is_alphabetic()).count() <= 3)
}

/// Small letters only, with one letter for the sounds that are spelled in several ways.
fn letters(text: &str) -> String {
    let plain: String = text.chars().filter(char::is_ascii_alphabetic).map(|c| c.to_ascii_lowercase()).collect();
    let mut out = String::with_capacity(plain.len());
    let mut rest = plain.as_str();
    while let Some(c) = rest.chars().next() {
        let (used, sounds) = match c {
            _ if rest.starts_with("sch") => (3, "S"),
            _ if rest.starts_with("tch") => (3, "C"),
            _ if rest.starts_with("sh") => (2, "S"),
            _ if rest.starts_with("ch") => (2, "C"),
            _ if rest.starts_with("th") => (2, "T"),
            _ if rest.starts_with("ph") => (2, "f"),
            _ if rest.starts_with("ck") => (2, "k"),
            _ if rest.starts_with("qu") => (2, "kw"),
            'c' if rest[1..].starts_with(['e', 'i', 'y']) => (1, "s"),
            'c' | 'q' => (1, "k"),
            'x' => (1, "ks"),
            'z' => (1, "s"),
            'y' => (1, "i"),
            _ => (1, &rest[..1]),
        };
        out.push_str(sounds);
        rest = &rest[used..];
    }
    out
}

const VOWEL: char = 'a';

/// What stays the same however a name is misheard: its consonants, and where there are vowels between them.
fn sound(letters: &str) -> String {
    let vowel = |c: char| matches!(c, 'a' | 'e' | 'i' | 'o' | 'u');
    let letters = if letters.len() > 1 { letters.strip_suffix('e').unwrap_or(letters) } else { letters };
    let all: Vec<char> = letters.chars().collect();
    let mut out = String::with_capacity(all.len());
    for (i, &c) in all.iter().enumerate() {
        // "super" and "supa" are the same.
        let silent = c == 'r' && i > 0 && vowel(all[i - 1]) && !all.get(i + 1).copied().is_some_and(vowel);
        let c = if vowel(c) { VOWEL } else { c };
        if !silent && !out.ends_with(c) {
            out.push(c);
        }
    }
    out
}

/// Letters to change, add or leave out to get from one to the other.
fn distance(a: &str, b: &str) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.bytes().enumerate() {
        let mut corner = std::mem::replace(&mut row[0], i + 1);
        for (j, y) in b.bytes().enumerate() {
            let next = (corner + usize::from(x != y)).min(row[j] + 1).min(row[j + 1] + 1);
            corner = std::mem::replace(&mut row[j + 1], next);
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(words: &str) -> Vec<String> {
        words.split(", ").filter(|w| !w.is_empty()).map(str::to_owned).collect()
    }

    fn mend(mine: &str, found: &str, text: &str) -> String {
        Names::from_lists(&list(mine), &list(found), "en").mend(text)
    }

    #[test]
    fn names_heard_as_other_words_are_put_right() {
        let found = "Supabase, Traefik, Kubernetes, Tailscale";
        for (said, meant) in [
            ("Let's use Super Base, not that.", "Let's use Supabase, not that."),
            ("Is the trefic config (cubernetes) done?", "Is the Traefik config (Kubernetes) done?"),
            ("the Cubanites' upgrade and tail scale's keys", "the Kubernetes' upgrade and Tailscale's keys"),
        ] {
            assert_eq!(mend("", found, said), meant);
        }
        assert_eq!(mend("Coolify, Shopify", "", "Give Kulifi a try, ask shop if I a question"), "Give Coolify a try, ask Shopify a question");
        assert_eq!(mend("Coolify, Shopify", "", "Kulifi and the shop if I run"), "Coolify and the Shopify run");
    }

    #[test]
    fn ordinary_words_stay() {
        let same = |mine, found, text: &str| assert_eq!(mend(mine, found, text), text);
        same("Klaviyo", "", "That is clever.");
        same("Claude Code", "", "The cloud code is broken.");
        same("", "String, Raymond", "How strange, the room and the hall.");
        same("", "String, Thanks, Kent, Android", "A strong man thinks he can't. He read and wrote.");
        same("", "Button, Tran", "He left but on the 5:15 train.");
        same("", "Kyung", "It was the King.");
        same("", "Supabase", "A super. Base camp\nand super\nbase.");
        same("", "Jason, Swift", "a swift jersey in blue");
        same("Shopify, Coolify", "", "I asked Shopify a question. Tell Coolify I want a Coolify.");
        same("", "Spotify, Umbrel, Netlify", "Give Spotify a try, ask Umbrel or a Netlify I know.");
        same("", "Checkout, Setup, Login, Signup, Backup, Callback, Everyday, Overtime", "Check out and set up. Log in, sign up, back up.");
        same("", "Checkout, Setup, Callback, Everyday, Overtime", "I check out every day, over time I call back.");
        same("", "", " Two  spaces, and\n\na line. ");
    }

    #[test]
    fn capitals_inside_a_name_are_kept() {
        assert_eq!(mend("", "PostgreSQL, Database", "Postgresql is a database."), "PostgreSQL is a database.");
        assert!(["Siobhan", "GitHub", "AWS"].into_iter().all(is_name));
        assert!(!["traffic", "WARNING", "42"].into_iter().any(is_name));
    }

    #[test]
    fn only_english_goes_by_sound() {
        let names = Names::from_lists(&[], &list("Supabase"), "de");
        assert_eq!(names.mend("super base"), "super base");
        assert_eq!(names.all, ["Supabase"]);
    }
}
