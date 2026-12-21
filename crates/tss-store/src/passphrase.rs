//! Rules, strength estimate and generator for the vault passphrase.

use bip39::Language;
use secrecy::{ExposeSecret, SecretString};
use unicode_normalization::UnicodeNormalization;
use zeroize::Zeroizing;

use crate::{Result, StoreError};

/// Minimum length, in characters.
pub const MIN_CHARS: usize = 12;
/// Lowest accepted `zxcvbn` score, from 0 to 4. A score of 3 means more than
/// 10^8 guesses, and scrypt makes each guess cost about one second.
const MIN_SCORE: u8 = 3;
/// `zxcvbn` gets slow with long input, and the estimate does not change.
const ESTIMATED_CHARS: usize = 100;
/// 8 words of a list of 2048 words give 88 random bits.
const GENERATED_WORDS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordList {
    English,
    French,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strength {
    /// From 0 (very weak) to 4 (strong).
    pub score: u8,
    pub long_enough: bool,
}

impl Strength {
    #[must_use]
    pub const fn is_accepted(self) -> bool {
        self.long_enough && self.score >= MIN_SCORE
    }
}

#[must_use]
pub fn estimate(passphrase: &SecretString) -> Strength {
    let normal = normalize(passphrase);
    let text = normal.expose_secret();
    let start: Zeroizing<String> = Zeroizing::new(text.chars().take(ESTIMATED_CHARS).collect());
    Strength {
        score: zxcvbn::zxcvbn(&start, &[]).score().into(),
        long_enough: text.chars().count() >= MIN_CHARS,
    }
}

/// Makes a random passphrase from a public word list.
pub fn generate(list: WordList) -> Result<SecretString> {
    let words = match list {
        WordList::English => Language::English,
        WordList::French => Language::French,
    }
    .word_list();
    let mut random = Zeroizing::new([0_u8; 2 * GENERATED_WORDS]);
    getrandom::fill(random.as_mut_slice())?;

    let mut passphrase = Zeroizing::new(String::with_capacity(GENERATED_WORDS * 16));
    for pair in random.chunks_exact(2) {
        // The list has 2^11 words, so 11 random bits choose without bias.
        let index = usize::from(u16::from_be_bytes([pair[0], pair[1]])) % words.len();
        if !passphrase.is_empty() {
            passphrase.push('-');
        }
        passphrase.push_str(words[index]);
    }
    Ok(normalize(&SecretString::from(passphrase.as_str())))
}

/// Refuses a passphrase that is too short or too easy to guess.
pub(crate) fn require_strong(passphrase: &SecretString) -> Result<()> {
    if estimate(passphrase).is_accepted() {
        Ok(())
    } else {
        Err(StoreError::WeakPassphrase)
    }
}

/// Two keyboards can produce the same letter in two ways. NFC gives one form.
pub(crate) fn normalize(passphrase: &SecretString) -> SecretString {
    let normal: Zeroizing<String> = Zeroizing::new(passphrase.expose_secret().nfc().collect());
    SecretString::from(normal.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn accepted(text: &str) -> bool {
        estimate(&SecretString::from(text)).is_accepted()
    }

    #[test]
    fn weak_passphrases_are_refused() {
        assert!(!accepted(""));
        assert!(!accepted("k7#Qz!m2xWp")); // Strong, but 11 characters.
        assert!(!accepted("passwordpassword"));
        assert!(!accepted("aaaaaaaaaaaaaaaa"));
        assert!(!accepted("123456789012"));
        assert!(accepted("velours-cactus-orbite-lundi"));
    }

    #[test]
    fn the_length_counts_characters_after_normalization() {
        // 6 letters, each followed by a combining accent.
        let decomposed = "e\u{301}".repeat(6);
        assert!(!estimate(&SecretString::from(decomposed)).long_enough);
    }

    #[test]
    fn generated_passphrases_are_strong_and_different() {
        for (list, language) in [
            (WordList::English, Language::English),
            (WordList::French, Language::French),
        ] {
            assert_eq!(language.word_list().len(), 2048);
            let first = generate(list).unwrap();
            let second = generate(list).unwrap();
            assert_ne!(first.expose_secret(), second.expose_secret());
            assert_eq!(first.expose_secret().split('-').count(), GENERATED_WORDS);
            assert!(estimate(&first).is_accepted());
        }
    }

    #[test]
    fn composed_and_decomposed_letters_are_equal() {
        let composed = normalize(&SecretString::from("\u{e9}t\u{e9}"));
        let decomposed = normalize(&SecretString::from("e\u{301}te\u{301}"));
        assert_eq!(composed.expose_secret(), decomposed.expose_secret());
    }
}
