//! Encrypted files (PROTOCOL.md, section 7). Everything is a stream, so a large
//! file does not have to fit in memory.

use std::fmt;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::iter;

use age::{Decryptor, Encryptor, pq};
use rand::{TryRngCore as _, rngs::OsRng};
use secrecy::ExposeSecret as _;
use sha2::{Digest as _, Sha256};
use thiserror::Error;
use tss_wire::{Attachment, padded_file_len};
use zeroize::Zeroizing;

const CHUNK: u64 = 64 * 1024;
const TAG: u64 = 16;

#[derive(Debug, Error)]
pub enum FileError {
    #[error("the file is too large: the limit is {max} bytes")]
    TooLarge { max: u64 },
    #[error("the source is not {expected} bytes long")]
    SourceLength { expected: u64 },
    #[error("the encrypted file does not match its size or its hash")]
    Mismatch,
    #[error("the file cannot be decrypted")]
    Undecryptable,
    #[error("file input or output failed: {0}")]
    Io(#[from] io::Error),
}

/// What the message must carry to open the file. The age recipient is part of
/// the secret, so it is never given out.
pub struct FileSecret {
    pub identity: Zeroizing<String>,
    pub sha256: [u8; 32],
    pub ciphertext_size: u64,
    pub plaintext_size: u64,
}

impl fmt::Debug for FileSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileSecret").finish_non_exhaustive()
    }
}

impl From<&Attachment> for FileSecret {
    fn from(attachment: &Attachment) -> Self {
        Self {
            identity: attachment.age_identity.clone(),
            sha256: attachment.ciphertext_sha256,
            ciphertext_size: attachment.ciphertext_size,
            plaintext_size: attachment.plaintext_size,
        }
    }
}

/// A random name for the server: 32 hexadecimal digits and `.bin`.
pub fn random_remote_name() -> String {
    use rand::Rng as _;
    format!("{:032x}.bin", OsRng.unwrap_err().random::<u128>())
}

/// Largest file that fits in `max_ciphertext` bytes once it is encrypted.
pub fn max_plaintext_len(max_ciphertext: u64) -> u64 {
    let payload = max_ciphertext.saturating_sub(HEADER_MAX);
    let chunks = payload.div_ceil(CHUNK + TAG);
    payload.saturating_sub(chunks * TAG)
}

/// Header and nonce: 1,643 bytes, and at most 190 for the random stanza that age
/// adds.
const HEADER_MAX: u64 = 1_900;

struct HashWriter<W> {
    inner: W,
    hash: Sha256,
    len: u64,
}

impl<W: Write> Write for HashWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let written = self.inner.write(buf)?;
        self.hash.update(&buf[..written]);
        self.len += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// Pads and encrypts `len` bytes of `source` with a new age identity.
pub fn encrypt(
    source: impl Read,
    len: u64,
    out: impl Write,
    max_ciphertext: u64,
) -> Result<FileSecret, FileError> {
    let max = max_plaintext_len(max_ciphertext);
    if len > max {
        return Err(FileError::TooLarge { max });
    }
    // Near the limit, less padding is better than a refused file.
    let padded = padded_file_len(len).min(max);
    let identity = pq::Identity::generate();
    let recipient = identity.to_public();
    let mut out = HashWriter {
        inner: out,
        hash: Sha256::new(),
        len: 0,
    };
    let mut writer = Encryptor::with_recipients(iter::once(&recipient as &dyn age::Recipient))
        .map_err(io::Error::other)?
        .wrap_output(&mut out)?;
    // Read one byte more, to notice a source that is longer than announced.
    if io::copy(&mut source.take(len + 1), &mut writer)? != len {
        return Err(FileError::SourceLength { expected: len });
    }
    io::copy(&mut io::repeat(0).take(padded - len), &mut writer)?;
    writer.finish()?;
    out.flush()?;
    Ok(FileSecret {
        identity: Zeroizing::new(identity.to_string().expose_secret().to_owned()),
        sha256: out.hash.finalize().into(),
        ciphertext_size: out.len,
        plaintext_size: len,
    })
}

/// Checks the size and the hash, and only then decrypts.
///
/// `out` can hold a partial file after an error: the caller deletes it.
pub fn decrypt(
    mut source: impl Read + Seek,
    secret: &FileSecret,
    mut out: impl Write,
) -> Result<(), FileError> {
    source.seek(SeekFrom::Start(0))?;
    let mut hash = HashWriter {
        inner: io::sink(),
        hash: Sha256::new(),
        len: 0,
    };
    io::copy(
        &mut (&mut source).take(secret.ciphertext_size.saturating_add(1)),
        &mut hash,
    )?;
    if hash.len != secret.ciphertext_size || hash.hash.finalize().as_slice() != secret.sha256 {
        return Err(FileError::Mismatch);
    }
    source.seek(SeekFrom::Start(0))?;

    let identity: pq::Identity = secret
        .identity
        .parse()
        .map_err(|_| FileError::Undecryptable)?;
    let mut reader = Decryptor::new(&mut source)
        .and_then(|d| d.decrypt(iter::once(&identity as &dyn age::Identity)))
        .map_err(|_| FileError::Undecryptable)?;
    if io::copy(&mut (&mut reader).take(secret.plaintext_size), &mut out)? != secret.plaintext_size
    {
        return Err(FileError::Undecryptable);
    }
    let mut buffer = [0u8; 8_192];
    loop {
        match reader.read(&mut buffer)? {
            0 => break,
            n if buffer[..n].iter().any(|&b| b != 0) => return Err(FileError::Undecryptable),
            _ => {}
        }
    }
    out.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    const LIMIT: u64 = 19_900_000;

    fn seal(data: &[u8], limit: u64) -> Result<(Vec<u8>, FileSecret), FileError> {
        let mut out = Vec::new();
        let secret = encrypt(data, data.len() as u64, &mut out, limit)?;
        Ok((out, secret))
    }

    fn open(file: &[u8], secret: &FileSecret) -> Result<Vec<u8>, FileError> {
        let mut out = Vec::new();
        decrypt(Cursor::new(file), secret, &mut out)?;
        Ok(out)
    }

    #[test]
    fn round_trip_hides_the_exact_size() {
        for len in [0usize, 1, 1_024, 65_535, 65_536, 65_537, 300_000] {
            let data: Vec<u8> = (0..len).map(|i| i as u8).collect();
            let (file, secret) = seal(&data, LIMIT).unwrap();
            assert_eq!(secret.ciphertext_size, file.len() as u64);
            assert_eq!(open(&file, &secret).unwrap(), data);
        }
        let sizes = [100_000, 100_100].map(|n| seal(&vec![1; n], LIMIT).unwrap().0.len());
        // age adds a random stanza to the header.
        assert!(sizes[0].abs_diff(sizes[1]) <= 190);
        let (a, b) = (seal(b"x", LIMIT).unwrap().1, seal(b"x", LIMIT).unwrap().1);
        assert_ne!(a.identity, b.identity);
    }

    #[test]
    fn respects_the_limit_of_the_instance() {
        for limit in [70_000u64, 200_000, 1_000_000] {
            let max = max_plaintext_len(limit);
            let (file, secret) = seal(&vec![1; max as usize], limit).unwrap();
            assert!(file.len() as u64 <= limit, "{} > {limit}", file.len());
            assert!(limit - file.len() as u64 <= 300, "too much margin");
            assert_eq!(open(&file, &secret).unwrap().len() as u64, max);
            let error = seal(&vec![1; max as usize + 1], limit).unwrap_err();
            assert!(matches!(error, FileError::TooLarge { max: m } if m == max));
        }
        assert_eq!(max_plaintext_len(100), 0);
    }

    #[test]
    fn refuses_a_source_of_another_length() {
        for announced in [2, 4] {
            let error = encrypt(&b"abc"[..], announced, io::sink(), LIMIT).unwrap_err();
            assert!(matches!(error, FileError::SourceLength { .. }));
        }
    }

    #[test]
    fn refuses_every_modification_before_decrypting() {
        let (file, secret) = seal(b"data", LIMIT).unwrap();
        for i in [0, 40, file.len() / 2, file.len() - 1] {
            let mut bad = file.clone();
            bad[i] ^= 1;
            assert!(matches!(open(&bad, &secret), Err(FileError::Mismatch)));
        }
        for bad in [&file[1..], &[&file[..], &[0]].concat(), &[]] {
            assert!(matches!(open(bad, &secret), Err(FileError::Mismatch)));
        }
    }

    #[test]
    fn refuses_a_secret_that_lies() {
        let (file, mut secret) = seal(b"data", LIMIT).unwrap();
        secret.plaintext_size = 3; // The last byte would be non-zero padding.
        assert!(matches!(
            open(&file, &secret),
            Err(FileError::Undecryptable)
        ));
        secret.plaintext_size = 5_000;
        assert!(open(&file, &secret).is_err());
        secret.plaintext_size = 4;
        secret.identity = seal(b"", LIMIT).unwrap().1.identity;
        assert!(open(&file, &secret).is_err());
        secret.identity = Zeroizing::new("AGE-SECRET-KEY-PQ-1".into());
        assert!(open(&file, &secret).is_err());
    }

    #[test]
    fn the_recipient_and_the_secret_are_not_shown() {
        let (file, secret) = seal(b"data", LIMIT).unwrap();
        assert_eq!(format!("{secret:?}"), "FileSecret { .. }");
        let identity: pq::Identity = secret.identity.parse().unwrap();
        let recipient = identity.to_public().to_string();
        assert!(!String::from_utf8_lossy(&file).contains(&recipient));
        assert!(random_remote_name().len() == 36 && random_remote_name() != random_remote_name());
    }
}
