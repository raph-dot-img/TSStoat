//! Verification of a release (SPEC.md, section 11).
//!
//! The release key also signs other software of its owner, so a valid signature is not enough:
//! the trusted comment must name this product and the version of the files.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha512};
use tss_crypto::minisign::{ReleaseError, verify_release};

/// The only key that this program accepts. It is never downloaded.
pub const KEY: &str = include_str!("../../../keys/release.minisign2.pub");
pub const SUMS: &str = "SHA512SUMS";
pub const SIGNATURE: &str = "SHA512SUMS.minisig2";
/// Largest size of the list, and of its signature.
pub const MAX_LIST: u64 = 64 * 1024;

const PRODUCT: &str = "TSStoat";
const FILE_PREFIX: &str = "tsstoat-";

type Hash = [u8; 64];

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0} cannot be read: {1}")]
    Read(String, #[source] std::io::Error),
    #[error("{SUMS} is malformed")]
    Malformed,
    #[error(transparent)]
    Signature(#[from] ReleaseError),
    #[error("{0} is not in the signed list")]
    NotListed(String),
    #[error("{0} is not the published file: its SHA-512 is different")]
    Different(String),
}

/// Version of a release: three numbers, nothing else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version([u32; 3]);

impl Version {
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('.').map(|part| {
            // `parse` alone accepts `+1` and `01`: one version must have one name.
            let plain = part.bytes().all(|b| b.is_ascii_digit());
            let short = part == "0" || !part.starts_with('0');
            part.parse().ok().filter(|_| plain && short)
        });
        let version = [parts.next()??, parts.next()??, parts.next()??];
        parts.next().is_none().then_some(Self(version))
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [major, minor, patch] = self.0;
        write!(f, "{major}.{minor}.{patch}")
    }
}

/// The signed list of the files of one release.
#[derive(Debug)]
pub struct Release {
    pub version: Version,
    files: BTreeMap<String, Hash>,
}

impl Release {
    /// Checks the signature, the product and the version, then gives the list.
    pub fn verify(key: &str, sums: &[u8], signature: &str) -> Result<Self, Error> {
        let release = Self::parse(sums).ok_or(Error::Malformed)?;
        let version = release.version.to_string();
        verify_release(key, sums, signature, PRODUCT, &version)?;
        Ok(release)
    }

    /// Reads lines `<128 hexadecimal digits>  tsstoat-<version>-<rest>`, all of one version.
    fn parse(sums: &[u8]) -> Option<Self> {
        let mut version = None;
        let mut files = BTreeMap::new();
        for line in std::str::from_utf8(sums).ok()?.lines() {
            let (hash, name) = line.split_once("  ")?;
            let safe = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_');
            if !name.bytes().all(safe) {
                return None;
            }
            let (of, rest) = name.strip_prefix(FILE_PREFIX)?.split_once('-')?;
            let of = Version::parse(of)?;
            if rest.is_empty() || *version.get_or_insert(of) != of {
                return None;
            }
            if files.insert(name.to_owned(), parse_hash(hash)?).is_some() {
                return None;
            }
        }
        Some(Self {
            version: version?,
            files,
        })
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.files.keys().map(String::as_str)
    }

    /// Name of the program for one platform.
    pub fn program(&self, target: &str) -> Option<&str> {
        let name = program_name(self.version, target);
        self.files.get_key_value(&name).map(|(name, _)| &**name)
    }

    /// Compares a file with the list.
    pub fn check(&self, name: &str, mut content: impl Read) -> Result<(), Error> {
        let expected = self
            .files
            .get(name)
            .ok_or_else(|| Error::NotListed(name.to_owned()))?;
        let mut hash = Sha512::new();
        let mut buffer = vec![0; 64 * 1024];
        loop {
            match content.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => hash.update(&buffer[..count]),
                Err(error) => return Err(Error::Read(name.to_owned(), error)),
            }
        }
        if hash.finalize()[..] == expected[..] {
            Ok(())
        } else {
            Err(Error::Different(name.to_owned()))
        }
    }
}

pub fn program_name(version: Version, target: &str) -> String {
    let suffix = if target.contains("windows") {
        ".exe"
    } else {
        ""
    };
    format!("{FILE_PREFIX}{version}-{target}{suffix}")
}

fn parse_hash(text: &str) -> Option<Hash> {
    let text = text.as_bytes();
    if text.len() != 128 {
        return None;
    }
    let digit = |b: u8| {
        char::from(b)
            .to_digit(16)
            .and_then(|d| u8::try_from(d).ok())
    };
    let mut hash = [0; 64];
    for (byte, pair) in hash.iter_mut().zip(text.as_chunks::<2>().0) {
        *byte = digit(pair[0])? << 4 | digit(pair[1])?;
    }
    Some(hash)
}

fn read_small(path: &Path) -> Result<Vec<u8>, Error> {
    let failed = |error| Error::Read(path.display().to_string(), error);
    let mut content = Vec::new();
    File::open(path)
        .map_err(failed)?
        .take(MAX_LIST + 1)
        .read_to_end(&mut content)
        .map_err(failed)?;
    if content.len() as u64 > MAX_LIST {
        return Err(Error::Malformed);
    }
    Ok(content)
}

/// Checks one file of a release. The list and its signature must be in the same folder. For the
/// list itself, checks every file that it names: none may be absent.
///
/// Gives the version and the names of the files that were checked.
pub fn verify_file(key: &str, path: &Path) -> Result<(Version, Vec<String>), Error> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| Error::NotListed(path.display().to_string()))?;
    let folder: PathBuf = path.parent().unwrap_or(Path::new("")).to_owned();
    let sums = read_small(&folder.join(SUMS))?;
    let signature = read_small(&folder.join(SIGNATURE))?;
    let signature = String::from_utf8(signature).map_err(|_| ReleaseError::Signature)?;
    let release = Release::verify(key, &sums, &signature)?;
    let names: Vec<String> = if name == SUMS || name == SIGNATURE {
        release.names().map(str::to_owned).collect()
    } else {
        vec![name.to_owned()]
    };
    for name in &names {
        if !release.files.contains_key(name) {
            return Err(Error::NotListed(name.clone()));
        }
        let path = folder.join(name);
        let file =
            File::open(&path).map_err(|error| Error::Read(path.display().to_string(), error))?;
        release.check(name, file)?;
    }
    Ok((release.version, names))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Key made for these files only. Its secret half was never stored.
    pub const TEST_KEY: &str = include_str!("../fixtures/release-sha512/throwaway.pub");
    pub const TEST_SUMS: &[u8] = include_bytes!("../fixtures/release-sha512/good/SHA512SUMS");
    pub const TEST_SIGNATURE: &str =
        include_str!("../fixtures/release-sha512/good/SHA512SUMS.minisig2");

    fn fixture(path: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/release-sha512")
            .join(path)
    }

    fn signature_error(key: &str, signature: &str) -> ReleaseError {
        match Release::verify(key, TEST_SUMS, signature).unwrap_err() {
            Error::Signature(error) => error,
            other => panic!("{other}"),
        }
    }

    #[test]
    fn versions_have_one_form() {
        let version = |text| Version::parse(text);
        assert_eq!(version("1.20.3").unwrap().to_string(), "1.20.3");
        assert!(version("1.9.0") < version("1.10.0"));
        for bad in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "01.2.3",
            "+1.2.3",
            "1.2.3-rc1",
            "v1.2.3",
            "1..3",
        ] {
            assert_eq!(version(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_release_is_verified() {
        let (version, names) = verify_file(TEST_KEY, &fixture("good/SHA512SUMS")).unwrap();
        assert_eq!(version.to_string(), "9.8.7");
        assert_eq!(names.len(), 2);
        let one = fixture("good").join(&names[0]);
        assert_eq!(verify_file(TEST_KEY, &one).unwrap().1, names[..1]);
    }

    #[test]
    fn a_changed_or_absent_file_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        for name in [SUMS, SIGNATURE] {
            std::fs::copy(fixture("good").join(name), folder.path().join(name)).unwrap();
        }
        let list = folder.path().join(SUMS);
        assert!(matches!(verify_file(TEST_KEY, &list), Err(Error::Read(..))));
        let release = Release::verify(TEST_KEY, TEST_SUMS, TEST_SIGNATURE).unwrap();
        for name in release.names() {
            std::fs::write(folder.path().join(name), "other").unwrap();
        }
        assert!(matches!(
            verify_file(TEST_KEY, &list),
            Err(Error::Different(_))
        ));
        assert!(matches!(
            verify_file(TEST_KEY, &folder.path().join("other.exe")),
            Err(Error::NotListed(_))
        ));
    }

    #[test]
    fn a_valid_signature_of_something_else_is_refused() {
        for name in [
            "other-product",
            "other-version",
            "no-version",
            "two-versions",
        ] {
            let signature =
                std::fs::read_to_string(fixture(&format!("bad/{name}.minisig2"))).unwrap();
            assert_eq!(
                signature_error(TEST_KEY, &signature),
                ReleaseError::WrongRelease,
                "{name}"
            );
        }
    }

    #[test]
    fn the_program_refuses_the_test_key() {
        assert_eq!(
            signature_error(KEY, TEST_SIGNATURE),
            ReleaseError::Signature
        );
    }

    /// The lists held SHA-256 before the first release (ADR 0002).
    #[test]
    fn a_list_of_sha256_is_refused() {
        let old = include_bytes!("../fixtures/release/good/SHA256SUMS");
        assert!(Release::parse(old).is_none());
    }

    #[test]
    fn a_strange_list_is_refused() {
        let hash = "0".repeat(128);
        let line = |name: &str| format!("{hash}  {name}\n");
        let good = line("tsstoat-1.2.3-a");
        assert!(Release::parse(good.as_bytes()).is_some());
        for bad in [
            String::new(),
            line("../tsstoat-1.2.3-a"),
            line("tsstoat-1.2.3-../a"),
            line("tsstoat-1.2.3-"),
            line("other-1.2.3-a"),
            format!("{good}{good}"),
            format!("{good}{}", line("tsstoat-1.2.4-b")),
            format!("{hash} *tsstoat-1.2.3-a\n"),
            format!("{}  tsstoat-1.2.3-a\n", "é".repeat(64)),
            format!("{good}\n"),
        ] {
            assert!(Release::parse(bad.as_bytes()).is_none(), "{bad:?}");
        }
    }
}
