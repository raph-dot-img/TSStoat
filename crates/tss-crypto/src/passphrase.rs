//! age files protected by a passphrase: the vault and the backups.

use std::io::{Read as _, Write as _};
use std::iter;
use std::time::{Duration, Instant};

use age::scrypt::{Identity, Recipient};
use age::{DecryptError, Decryptor, Encryptor};
use secrecy::{ExposeSecret as _, SecretString};
use thiserror::Error;
use unicode_normalization::UnicodeNormalization as _;
use zeroize::Zeroizing;

const TARGET: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum PassphraseError {
    /// The passphrase is wrong. Damage to the 32 bytes of the encrypted file key
    /// gives the same error: age cannot tell these two cases apart.
    #[error("wrong passphrase")]
    WrongPassphrase,
    #[error("the file is damaged or is not a passphrase-protected age file")]
    Damaged,
    /// The file asks for more work than we accept, so it may be hostile.
    #[error("the file asks for an excessive work factor")]
    ExcessiveWork,
    #[error("the file is too large")]
    TooLarge,
    #[error("encryption failed")]
    Encryption,
}

/// scrypt work factor: `N = 2^value`, `r = 8`, `p = 1`. Memory use is
/// `2^value` KiB: 128 MiB for [`WorkFactor::MIN`], 1 GiB for [`WorkFactor::MAX`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct WorkFactor(u8);

impl WorkFactor {
    /// Never write a weaker file, even on a slow machine.
    pub const MIN: Self = Self(17);
    /// Never write or open a file above this value.
    pub const MAX: Self = Self(20);

    /// Moves `value` into the permitted range.
    pub fn clamped(value: u8) -> Self {
        Self(value.clamp(Self::MIN.0, Self::MAX.0))
    }

    pub fn get(self) -> u8 {
        self.0
    }
}

/// Minimum length of a new passphrase, in characters.
pub const MIN_CHARS: usize = 12;
/// Lowest accepted `zxcvbn` score, from 0 to 4. A score of 3 means more than
/// 10^8 guesses, and scrypt makes each guess cost about one second.
const MIN_SCORE: u8 = 3;
/// `zxcvbn` gets slow with long input, and the estimate does not change.
const ESTIMATED_CHARS: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strength {
    /// From 0 (very weak) to 4 (strong).
    pub score: u8,
    /// Logarithm in base 2 of the estimated number of guesses.
    pub bits: u32,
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
    let entropy = zxcvbn::zxcvbn(&start, &[]);
    Strength {
        score: entropy.score().into(),
        // The conversion of a float saturates: it cannot fail.
        bits: (entropy.guesses_log10() * std::f64::consts::LOG2_10) as u32,
        long_enough: text.chars().count() >= MIN_CHARS,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("the passphrase is too short or too easy to guess")]
pub struct WeakPassphrase;

/// Refuses a new passphrase that is too short or too easy to guess.
pub fn require_strong(passphrase: &SecretString) -> Result<(), WeakPassphrase> {
    if estimate(passphrase).is_accepted() {
        Ok(())
    } else {
        Err(WeakPassphrase)
    }
}

/// Two keyboards can produce the same letter in two ways. NFC gives one form.
/// [`seal`] and [`open`] use the passphrase as it is, so call this first.
#[must_use]
pub fn normalize(passphrase: &SecretString) -> SecretString {
    let normal: Zeroizing<String> = Zeroizing::new(passphrase.expose_secret().nfc().collect());
    SecretString::from(normal.as_str())
}

/// Finds the work factor that takes about one second on this machine.
pub fn calibrate() -> Result<WorkFactor, PassphraseError> {
    const SAMPLE: u8 = 14;
    let start = Instant::now();
    encryptor(&SecretString::from("calibration"), SAMPLE)?;
    Ok(scale(SAMPLE, start.elapsed()))
}

/// The cost of scrypt is proportional to `N`.
fn scale(mut value: u8, mut time: Duration) -> WorkFactor {
    while value < WorkFactor::MAX.0 && time * 2 <= TARGET {
        value += 1;
        time *= 2;
    }
    WorkFactor::clamped(value)
}

fn encryptor(passphrase: &SecretString, work: u8) -> Result<Encryptor, PassphraseError> {
    let mut recipient = Recipient::new(copy(passphrase));
    recipient.set_work_factor(work);
    Encryptor::with_recipients(iter::once(&recipient as &dyn age::Recipient))
        .map_err(|_| PassphraseError::Encryption)
}

// age has its own `secrecy` re-export, which is the same type.
fn copy(passphrase: &SecretString) -> SecretString {
    SecretString::from(passphrase.expose_secret())
}

/// Encrypts `plaintext` into a binary age file.
pub fn seal(
    plaintext: &[u8],
    passphrase: &SecretString,
    work: WorkFactor,
) -> Result<Vec<u8>, PassphraseError> {
    let mut out = Vec::with_capacity(plaintext.len() + 1024);
    let mut writer = encryptor(passphrase, work.0)?
        .wrap_output(&mut out)
        .map_err(|_| PassphraseError::Encryption)?;
    writer
        .write_all(plaintext)
        .and_then(|()| writer.finish())
        .map_err(|_| PassphraseError::Encryption)?;
    Ok(out)
}

/// Opens a file made by [`seal`], or by the `age -p` tool. `max_len` limits the
/// size of the file.
pub fn open(
    file: &[u8],
    passphrase: &SecretString,
    max_len: usize,
) -> Result<Zeroizing<Vec<u8>>, PassphraseError> {
    if file.len() > max_len {
        return Err(PassphraseError::TooLarge);
    }
    let decryptor = Decryptor::new_buffered(file).map_err(|_| PassphraseError::Damaged)?;
    if !decryptor.is_scrypt() {
        return Err(PassphraseError::Damaged);
    }
    let mut identity = Identity::new(copy(passphrase));
    identity.set_max_work_factor(WorkFactor::MAX.0);
    let mut reader = decryptor
        .decrypt(iter::once(&identity as &dyn age::Identity))
        .map_err(|e| match e {
            DecryptError::DecryptionFailed => PassphraseError::WrongPassphrase,
            DecryptError::ExcessiveWork { .. } => PassphraseError::ExcessiveWork,
            _ => PassphraseError::Damaged,
        })?;
    // The plaintext is shorter than the file, so this buffer never grows. A
    // growing buffer would leave copies of the plaintext in freed memory.
    let mut plaintext = Zeroizing::new(Vec::with_capacity(file.len()));
    reader
        .read_to_end(&mut plaintext)
        .map_err(|_| PassphraseError::Damaged)?;
    Ok(plaintext)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAX: usize = 1 << 20;

    fn phrase(s: &str) -> SecretString {
        SecretString::from(s)
    }

    #[test]
    fn round_trip_and_distinct_errors() {
        let file = seal(b"master key", &phrase("correct"), WorkFactor::MIN).unwrap();
        let open = |file: &[u8], p| open(file, &phrase(p), MAX);
        assert_eq!(open(&file, "correct").unwrap().as_slice(), b"master key");
        assert_eq!(open(&file, "wrong"), Err(PassphraseError::WrongPassphrase));

        // The last byte is in the payload, and byte 30 is in the header.
        for index in [file.len() - 1, 30] {
            let mut damaged = file.clone();
            damaged[index] ^= 1;
            assert_eq!(open(&damaged, "correct"), Err(PassphraseError::Damaged));
        }
        assert_eq!(
            open(&file[..file.len() - 1], "correct"),
            Err(PassphraseError::Damaged)
        );
        assert_eq!(open(b"", "correct"), Err(PassphraseError::Damaged));
    }

    #[test]
    fn refuses_hostile_work_factor_and_size() {
        let mut file = Vec::new();
        // 2^10 work, then a header that claims 2^40. The claim is read first.
        encryptor(&phrase("p"), 10)
            .unwrap()
            .wrap_output(&mut file)
            .unwrap()
            .finish()
            .unwrap();
        let at = file.windows(4).position(|w| w == b" 10\n").unwrap();
        file[at + 1] = b'4';
        assert_eq!(
            open(&file, &phrase("p"), MAX),
            Err(PassphraseError::ExcessiveWork)
        );
        assert_eq!(
            open(&file, &phrase("p"), 10),
            Err(PassphraseError::TooLarge)
        );
    }

    #[test]
    fn weak_passphrases_are_refused() {
        for weak in ["", "k7#Qz!m2xWp", "passwordpassword", "123456789012"] {
            assert_eq!(require_strong(&phrase(weak)), Err(WeakPassphrase));
        }
        // 11 letters and an accent: 11 characters after normalization.
        assert!(!estimate(&phrase("k7#Qz!m2xWe\u{301}")).long_enough);
        assert_eq!(
            require_strong(&phrase("velours-cactus-orbite-lundi")),
            Ok(())
        );
    }

    #[test]
    fn refuses_a_file_for_a_key() {
        let recipient = age::pq::Identity::generate().to_public();
        let mut file = Vec::new();
        Encryptor::with_recipients(iter::once(&recipient as _))
            .unwrap()
            .wrap_output(&mut file)
            .unwrap()
            .finish()
            .unwrap();
        assert_eq!(
            open(&file, &phrase("p"), MAX),
            Err(PassphraseError::Damaged)
        );
    }

    #[test]
    fn scale_targets_one_second_within_bounds() {
        let ms = Duration::from_millis;
        assert_eq!(scale(14, ms(60)).get(), 18); // 960 ms at 2^18
        assert_eq!(scale(14, ms(5_000)), WorkFactor::MIN);
        assert_eq!(scale(14, ms(0)), WorkFactor::MAX);
        assert_eq!(WorkFactor::clamped(3), WorkFactor::MIN);
        let work = calibrate().unwrap();
        assert!((WorkFactor::MIN..=WorkFactor::MAX).contains(&work));
    }
}
