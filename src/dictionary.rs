//! Which words are plain English. macOS has a list.

use std::sync::LazyLock;

const LIST: &str = "/usr/share/dict/words";
/// The list has "think", but not "thinks".
const ENDINGS: [&str; 8] = ["s", "es", "d", "ed", "ing", "er", "r", "ly"];
/// Also names or letters in the list, but far more often not.
const PLAIN: [&str; 7] = ["a", "as", "for", "may", "no", "the", "will"];

/// Asked a few times a dictation at most, so there is no need for an index.
static WORDS: LazyLock<String> = LazyLock::new(|| format!("\n{}\n", std::fs::read_to_string(LIST).unwrap_or_default()));

fn listed(word: &str) -> bool {
    WORDS.contains(&format!("\n{word}\n"))
}

/// Whether `word`, in small letters, is in the list, `inflected` or not. Without a list, every word may be one.
pub fn has(word: &str, inflected: bool) -> bool {
    let known = |w: &str| listed(w) || listed(&crate::text::capitalised(w));
    WORDS.len() < 3
        || known(word)
        || inflected && ENDINGS.iter().filter_map(|end| word.strip_suffix(end)).any(|stem| known(stem) || known(&format!("{stem}e")))
}

/// Whether `word` has a capital only because it starts a sentence: "Because", but neither "I'm" nor "London".
pub fn small(word: &str) -> bool {
    let word = word.trim_matches(|c: char| !c.is_alphanumeric()).replace('\u{2019}', "'");
    if !word.is_ascii() || word.chars().skip(1).any(char::is_uppercase) || !listed("the") {
        return false;
    }
    let low = word.to_lowercase();
    if low.ends_with("n't") {
        return true;
    }
    let stem = low.split('\'').next().unwrap_or_default();
    PLAIN.contains(&stem) || !listed(&crate::text::capitalised(stem)) && has(stem, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_keep_their_capital() {
        for word in ["Because", "The", "We'll", "Don't", "Things", "It\u{2019}s", "Has,"] {
            assert!(small(word), "{word}");
        }
        for word in ["I", "I'm", "London", "Monday", "John's", "GitHub", "AWS", "Привет", "42", ""] {
            assert!(!small(word), "{word}");
        }
    }
}
