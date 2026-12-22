//! Generator for the vault passphrase. The rules and the strength estimate come
//! from `tss-crypto`, because backups use them too.

use bip39::Language;
use secrecy::SecretString;
pub use tss_crypto::passphrase::{MIN_CHARS, Strength, estimate};
pub(crate) use tss_crypto::passphrase::{normalize, require_strong};
use zeroize::Zeroizing;

use crate::Result;

/// 8 words of a list of 2048 words give 88 random bits.
const GENERATED_WORDS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordList {
    English,
    French,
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
    for pair in random.as_chunks::<2>().0 {
        // The list has 2^11 words, so 11 random bits choose without bias.
        let index = usize::from(u16::from_be_bytes(*pair)) % words.len();
        if !passphrase.is_empty() {
            passphrase.push('-');
        }
        passphrase.push_str(words[index]);
    }
    Ok(normalize(&SecretString::from(passphrase.as_str())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use secrecy::ExposeSecret;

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
}
