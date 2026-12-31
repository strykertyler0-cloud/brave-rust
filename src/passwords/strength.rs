//! New passwords, and how good the ones in use are.

use serde::{Deserialize, Serialize};

use crate::webview::random_below;

/// Without the characters that look alike.
const LETTERS: &[u8] = b"abcdefghijkmnopqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ";
const DIGITS: &[u8] = b"23456789";
const SIGNS: &[u8] = b"!#$%&*+-=?@_";
/// Fields that say nothing about a limit take at least this much.
pub const USUAL_LENGTH: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recipe {
    pub length: usize,
    pub digits: bool,
    pub signs: bool,
}

impl Default for Recipe {
    fn default() -> Self {
        Self { length: USUAL_LENGTH, digits: true, signs: true }
    }
}

/// A password by chance alone, with at least one of each kind that is asked for.
pub fn generate(recipe: Recipe) -> String {
    let length = recipe.length.clamp(8, 64);
    let kinds: Vec<&[u8]> = [(true, LETTERS), (recipe.digits, DIGITS), (recipe.signs, SIGNS)]
        .into_iter()
        .filter_map(|(wanted, kind)| wanted.then_some(kind))
        .collect();
    let all = kinds.concat();
    let pick = |from: &[u8]| char::from(from[random_below(from.len())]);
    let mut out: Vec<char> = kinds.iter().map(|kind| pick(kind)).collect();
    out.extend((out.len()..length).map(|_| pick(&all)));
    for i in (1..out.len()).rev() {
        out.swap(i, random_below(i + 1));
    }
    out.into_iter().collect()
}

/// Words and rows of keys that every list of guesses begins with.
const GUESSED: [&str; 40] = [
    "password", "passwort", "qwerty", "qwertz", "azerty", "asdf", "zxcv", "letmein", "welcome", "admin", "login", "dragon", "monkey", "football",
    "baseball", "soccer", "iloveyou", "sunshine", "princess", "master", "shadow", "superman", "batman", "trustno1", "hello", "freedom", "whatever",
    "secret", "michael", "jordan", "charlie", "pokemon", "minecraft", "starwars", "computer", "internet", "google", "summer", "winter", "changeme",
];

/// Roughly how many bits a program that knows people has to guess, from what the password
/// is made of: known words, runs, repeats and years count for little.
fn bits(password: &str) -> f32 {
    let lower = password.to_lowercase().replace(['0', '1', '3', '4', '5', '7', '@', '$'], "*");
    let plain = password.to_lowercase();
    let chars: Vec<char> = password.chars().collect();
    let has = |test: fn(&char) -> bool| chars.iter().any(test);
    let kinds = [
        (has(char::is_ascii_lowercase as fn(&char) -> bool), 26.0),
        (has(char::is_ascii_uppercase), 26.0),
        (has(char::is_ascii_digit), 10.0),
        (has(|c| c.is_ascii() && !c.is_ascii_alphanumeric()), 30.0),
        (has(|c| !c.is_ascii()), 100.0),
    ];
    let pool: f32 = kinds.iter().filter(|(there, _)| *there).map(|(_, size)| size).sum();
    let each = pool.max(1.0).log2();

    // A character that follows from the one before it adds next to nothing.
    let step = |a: char, b: char| (b as i64 - a as i64).abs() <= 1;
    let mut free = chars.len().min(1) as f32;
    for pair in chars.windows(2) {
        free += if step(pair[0], pair[1]) { 0.25 } else { 1.0 };
    }
    let mut bits = free * each;

    let disguised = |word: &str| {
        let word: String = word.chars().map(|c| if "oiesat".contains(c) { '*' } else { c }).collect();
        let text: String = lower.chars().map(|c| if "oiesatl".contains(c) { '*' } else { c }).collect();
        word.chars().filter(|c| *c != '*').count() > 2 && text.contains(&word)
    };
    if let Some(word) = GUESSED.iter().filter(|w| plain.contains(*w) || disguised(w)).max_by_key(|w| w.len()) {
        bits -= (word.len() as f32 * each - 6.0).max(0.0);
    }
    let years = plain.as_bytes().windows(4).any(|w| (w.starts_with(b"19") || w.starts_with(b"20")) && w.iter().all(u8::is_ascii_digit));
    if years {
        bits -= 4.0 * each - 6.0;
    }
    // The same few characters again and again.
    let different = chars.iter().collect::<std::collections::HashSet<_>>().len() as f32;
    bits.min(different * each).max(0.0)
}

/// 0 is guessed at once, 4 not at all.
pub fn strength(password: &str) -> u8 {
    match bits(password) {
        b if b < 28.0 => 0,
        b if b < 40.0 => 1,
        b if b < 54.0 => 2,
        b if b < 72.0 => 3,
        _ => 4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_passwords_have_what_was_asked_for() {
        for length in [8, 12, 20, 64] {
            let all = generate(Recipe { length, digits: true, signs: true });
            assert_eq!(all.len(), length);
            assert!(all.bytes().any(|c| DIGITS.contains(&c)) && all.bytes().any(|c| SIGNS.contains(&c)));
            assert!(all.bytes().any(|c| LETTERS.contains(&c)));
        }
        let plain = generate(Recipe { length: 30, digits: false, signs: false });
        assert!(plain.bytes().all(|c| LETTERS.contains(&c)));
        assert_eq!(generate(Recipe { length: 3, digits: true, signs: true }).len(), 8);
        assert!(generate(Recipe::default()) != generate(Recipe::default()));
        assert_eq!(strength(&generate(Recipe::default())), 4);
    }

    #[test]
    fn every_character_is_as_likely_as_the_next() {
        let many: String = (0..400).map(|_| generate(Recipe { length: 64, digits: false, signs: false })).collect();
        let expected = many.len() as f64 / LETTERS.len() as f64;
        for letter in LETTERS {
            let count = many.bytes().filter(|c| c == letter).count() as f64;
            assert!((count - expected).abs() < expected * 0.3, "{} came {count} times", *letter as char);
        }
    }

    #[test]
    fn what_people_choose_is_weak() {
        for weak in ["", "123456", "password", "Password1", "P@ssw0rd2024", "qwerty123", "aaaaaaaaaaaa", "abcdefghijkl", "Summer2025!", "ada"] {
            assert!(strength(weak) <= 1, "{weak} got {}", strength(weak));
        }
        assert!(strength("kX9#vw2!") >= 2);
        assert!(strength("correct horse battery staple") >= 3);
        assert_eq!(strength("vT7qLz!m4KpR2wXe"), 4);
    }
}
