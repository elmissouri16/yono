//! What the user puts right after a dictation, to offer it for My Words. The text field is read while its last dictation
//! may still be corrected. Nothing of it is kept but the corrected word.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::{dictionary, screen, text};

/// How often to look, and how many times.
const LOOK: Duration = Duration::from_millis(700);
const LOOKS: usize = 90;
/// Letters that may differ, of all: "cool if I" and "Coolify" sound alike, "Friday" and "Monday" don't.
const DIFFERENT: f32 = 0.45;
/// Spellings of the same sound.
const SOUNDS: [(&str, &str); 9] = [("ph", "f"), ("ck", "k"), ("oo", "u"), ("ee", "i"), ("c", "k"), ("q", "k"), ("y", "i"), ("z", "s"), ("x", "ks")];

/// A word that the user wrote in place of another.
#[derive(Clone, Debug, PartialEq)]
pub struct Correction {
    pub word: String,
    pub heard: String,
}

/// Watches the field in front for corrections of `written`, until `newest` moves on from `mine`.
pub fn watch(written: Vec<String>, newest: Arc<AtomicU64>, mine: u64, found: impl Fn(Correction) + Send + 'static) {
    std::thread::spawn(move || {
        let (mut app, mut told, mut before) = (None, Vec::new(), Vec::new());
        for _ in 0..LOOKS {
            std::thread::sleep(LOOK);
            if newest.load(Ordering::Relaxed) != mine {
                return;
            }
            let Some((pid, field)) = screen::front_field() else { continue };
            if *app.get_or_insert(pid) != pid {
                continue;
            }
            let now: Vec<_> = written.iter().flat_map(|w| corrections(w, &field)).collect();
            // Seen twice: the first time, the user may still be typing it.
            for correction in now.iter().filter(|c| before.contains(*c)) {
                if !told.contains(correction) {
                    told.push(correction.clone());
                    found(correction.clone());
                }
            }
            before = now;
        }
    });
}

/// The names and terms in `field` that are in place of something in `written`.
pub fn corrections(written: &str, field: &str) -> Vec<Correction> {
    let (old, new): (Vec<_>, Vec<_>) = (written.split_whitespace().collect(), field.split_whitespace().collect());
    let changes = changes(&old, &new).unwrap_or_default();
    let trim = |words: &[&str]| words.join(" ").trim_matches(|c: char| !c.is_alphanumeric()).to_owned();
    let mut found: Vec<Correction> = Vec::new();
    for (from, to) in changes {
        let begins = |words: &[&str], at: usize| at == 0 || words[at - 1].ends_with(['.', '!', '?', ':', '•']);
        let starts = begins(&old, from.start) || begins(&new, to.start);
        // A sentence that now ends in the middle of it.
        let split = new[to.start..to.end - 1].iter().any(|w| w.ends_with(['.', '!', '?', ',', ':']));
        let (heard, word) = (trim(&old[from]), trim(&new[to]));
        if !split && is_term(&word, &heard, starts) && alike(&word, &heard) && !found.iter().any(|c| c.word == word) {
            found.push(Correction { word, heard });
        }
    }
    found
}

/// Whether `word` is worth listening for, and not a plain word that the user chose instead.
fn is_term(word: &str, heard: &str, starts_sentence: bool) -> bool {
    if word == heard || word.chars().count() < 2 || !word.chars().any(char::is_alphabetic) {
        return false;
    }
    let capital = |w: &str| w.chars().next().is_some_and(char::is_uppercase);
    if word.to_lowercase() == heard.to_lowercase() {
        // "github" to "GitHub", and not "the" to "The".
        return word.chars().skip(1).any(char::is_uppercase) || (capital(word) && !starts_sentence);
    }
    word.split([' ', '-']).any(|w| {
        let plain = w.trim_matches(|c: char| !c.is_alphanumeric());
        let known = dictionary::has(&plain.to_lowercase(), true);
        plain.chars().skip(1).any(char::is_uppercase) || (capital(plain) && !(starts_sentence && dictionary::small(plain))) || (!known && plain.chars().count() > 3)
    })
}

fn alike(a: &str, b: &str) -> bool {
    let letters = |s: &str| {
        let plain: String = s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
        let mut letters: Vec<_> = SOUNDS.iter().fold(plain, |s, (from, to)| s.replace(from, to)).chars().collect();
        letters.dedup();
        letters
    };
    let (a, b) = (letters(a), letters(b));
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let best = (corner + usize::from(x != y)).min(row[j] + 1).min(row[j + 1] + 1);
            corner = std::mem::replace(&mut row[j + 1], best);
        }
    }
    row[b.len()] as f32 <= DIFFERENT * a.len().max(b.len()) as f32
}

type Span = std::ops::Range<usize>;

/// What is different where `old` is in `new`: words of the one, and of the other in their place. None when it isn't there.
fn changes(old: &[&str], new: &[&str]) -> Option<Vec<(Span, Span)>> {
    // The fewest words to change, for the first `i` of `old` to end at `j` in `new`. It may start anywhere there.
    let same = |i: usize, j: usize| text::same(old[i], new[j]);
    let mut cost = vec![vec![0usize; new.len() + 1]; old.len() + 1];
    for i in 1..=old.len() {
        cost[i][0] = i;
        for j in 1..=new.len() {
            cost[i][j] = (cost[i - 1][j - 1] + usize::from(!same(i - 1, j - 1))).min(cost[i - 1][j] + 1).min(cost[i][j - 1] + 1);
        }
    }
    // The last one: that is the newest.
    let end = (0..=new.len()).rev().min_by_key(|&j| cost[old.len()][j])?;
    if cost[old.len()][end] * 2 > old.len() {
        return None;
    }
    let (mut i, mut j, mut found) = (old.len(), end, Vec::new());
    let mut open: Option<(usize, usize)> = None;
    while i > 0 {
        let here = cost[i][j];
        if j > 0 && same(i - 1, j - 1) && here == cost[i - 1][j - 1] {
            if let Some((to_i, to_j)) = open.take() {
                found.push((i..to_i, j..to_j));
            }
            (i, j) = (i - 1, j - 1);
            if old[i] != new[j] {
                found.push((i..i + 1, j..j + 1));
            }
            continue;
        }
        open.get_or_insert((i, j));
        if j > 0 && here == cost[i - 1][j - 1] + 1 {
            (i, j) = (i - 1, j - 1);
        } else if here == cost[i - 1][j] + 1 {
            i -= 1;
        } else {
            j -= 1;
        }
    }
    if let Some((to_i, to_j)) = open {
        found.push((i..to_i, j..to_j));
    }
    found.reverse();
    // "cloud code" to "Claude Code" is one change.
    let mut joined: Vec<(Span, Span)> = Vec::new();
    for (from, to) in found {
        match joined.last_mut() {
            Some((a, b)) if a.end == from.start && b.end == to.start => (a.end, b.end) = (from.end, to.end),
            _ => joined.push((from, to)),
        }
    }
    // More than a name is another sentence.
    joined.retain(|(from, to)| (1..=4).contains(&from.len()) && (1..=3).contains(&to.len()));
    Some(joined)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corrected_names_are_found_where_they_are() {
        for (written, field, words) in [
            ("We deploy it on cool if I today.", "Hi all. We deploy it on Coolify today. Thanks!", &["Coolify"][..]),
            ("Push it to git hub and tell cloud code.", "Push it to GitHub and tell Claude Code.", &["GitHub", "Claude Code"]),
            ("It is on my um brella at home.", "It is on my Umbrel at home.", &["Umbrel"]),
            ("cooler fi is running at home.", "Coolify is running at home.", &["Coolify"]),
            ("Run cube control again, please.", "Run kubectl again, please.", &["kubectl"]),
            ("I asked shopify about it.", "I asked Shopify about it.", &["Shopify"]),
            ("We deploy it on Kulifi at home.", "We deploy it on Coolify at home.", &["Coolify"]),
            // Another word, a comma, a new start and more text are no names.
            ("We meet on Friday at the office.", "We meet on Monday at the office.", &[]),
            ("we can go there now", "We can go their now.", &[]),
            ("Send it to them today.", "Send it to them right away, today or tomorrow.", &[]),
            ("we can go now we have time", "We can go now. We have time.", &[]),
            // It was sent, and something else is there.
            ("We deploy it on cool if I today.", "Coolify is great", &[]),
            ("We deploy it on cool if I today.", "", &[]),
            ("", "Coolify", &[]),
        ] {
            let found: Vec<_> = corrections(written, field).into_iter().map(|c| c.word).collect();
            assert_eq!(found, words, "{written} -> {field}");
        }
        assert_eq!(corrections("We use cool if I here.", "We use Coolify, here.")[0].heard, "cool if I");
    }
}
