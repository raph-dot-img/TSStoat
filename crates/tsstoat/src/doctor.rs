//! `tsstoat doctor`: checks the system without changing it and without using the network.
//!
//! The report holds no account, no name of a contact and no address, so a user can publish it.

use std::net::{Ipv4Addr, TcpListener};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tss_crypto::minisign::{ReleaseError, verify_release};

use crate::{release, update};

/// 2026-12-01. A clock before this date is wrong, and certificates then look invalid.
const OLDEST_DATE: Duration = Duration::from_secs(1_796_083_200);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    Ok,
    /// The program works, but the user should know.
    Warning,
    Failure,
}

struct Finding {
    level: Level,
    text: String,
}

fn finding(level: Level, text: impl Into<String>) -> Finding {
    Finding {
        level,
        text: text.into(),
    }
}

fn when(passes: bool, otherwise: Level, good: &str, bad: &str) -> Finding {
    if passes {
        finding(Level::Ok, good)
    } else {
        finding(otherwise, bad)
    }
}

/// Prints the report. Gives `false` if the program cannot work here.
///
/// `data` is the folder of the profiles, if the system gives one.
pub fn run(data: Option<&Path>) -> bool {
    println!("tsstoat {}", env!("CARGO_PKG_VERSION"));
    let mut findings = vec![
        platform(),
        memory(),
        clock(SystemTime::now()),
        key(release::KEY),
        when(
            tss_stoat::tls_config(&[], false).is_ok(),
            Level::Failure,
            "the certificates of the system can be used",
            "the certificates of the system cannot be used: no connection is possible",
        ),
        when(
            TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).is_ok(),
            Level::Failure,
            "the local interface can listen on 127.0.0.1",
            "the local interface cannot listen on 127.0.0.1",
        ),
    ];
    match data {
        Some(data) => findings.extend(folder(data)),
        None => findings.push(finding(
            Level::Failure,
            "the system gives no folder for the data",
        )),
    }
    for finding in &findings {
        let mark = match finding.level {
            Level::Ok => "ok     ",
            Level::Warning => "warning",
            Level::Failure => "FAIL   ",
        };
        println!("{mark} {}", finding.text);
    }
    findings
        .iter()
        .all(|finding| finding.level != Level::Failure)
}

fn platform() -> Finding {
    match update::platform() {
        Some(name) => finding(Level::Ok, format!("platform {name}")),
        None => finding(
            Level::Warning,
            "no program is published for this platform: `update check` does not work",
        ),
    }
}

fn memory() -> Finding {
    // `main` stops when this protection fails.
    when(
        cfg!(unix),
        Level::Warning,
        "a crash writes no memory to the disk",
        "a crash report of the system could contain messages or keys",
    )
}

fn clock(now: SystemTime) -> Finding {
    when(
        now.duration_since(UNIX_EPOCH)
            .is_ok_and(|now| now >= OLDEST_DATE),
        Level::Failure,
        "the date of the system is plausible",
        "the date of the system is wrong: connections and timers will fail",
    )
}

fn key(text: &str) -> Finding {
    // An empty signature: the answer says if the key itself was accepted.
    let usable = verify_release(text, b"", "", "", "") == Err(ReleaseError::Signature);
    when(
        usable,
        Level::Failure,
        "the key of the releases can be used",
        "the key of the releases cannot be used: this program is damaged",
    )
}

#[cfg(unix)]
fn others_can_read(path: &Path) -> std::io::Result<bool> {
    use std::os::unix::fs::PermissionsExt;
    Ok(std::fs::symlink_metadata(path)?.permissions().mode() & 0o077 != 0)
}

#[cfg(unix)]
fn folder(data: &Path) -> Vec<Finding> {
    let entries = match std::fs::read_dir(data) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return vec![finding(Level::Ok, "there is no data folder yet")];
        }
        Err(_) => {
            return vec![finding(Level::Failure, "the data folder cannot be read")];
        }
    };
    let paths = entries
        .flatten()
        .map(|entry| entry.path())
        .flat_map(|path| {
            let inside = std::fs::read_dir(&path)
                .into_iter()
                .flatten()
                .flatten()
                .map(|entry| entry.path());
            inside.chain([path.clone()]).collect::<Vec<_>>()
        });
    let open = paths
        .chain([data.to_owned()])
        .any(|path| others_can_read(&path).unwrap_or(false));
    vec![when(
        !open,
        Level::Failure,
        "only this user can read the data folder",
        "other users can read a part of the data folder: use `chmod -R go= <folder>`",
    )]
}

#[cfg(not(unix))]
fn folder(data: &Path) -> Vec<Finding> {
    vec![when(
        !data.exists() || data.is_dir(),
        Level::Failure,
        "the data folder can be used. Its access list is not checked",
        "the place of the data folder is a file",
    )]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_embedded_key_is_usable_and_another_text_is_not() {
        assert_eq!(key(release::KEY).level, Level::Ok);
        assert_eq!(key("untrusted comment: x\nAAAA").level, Level::Failure);
    }

    #[test]
    fn a_wrong_date_is_found() {
        assert_eq!(clock(UNIX_EPOCH).level, Level::Failure);
        assert_eq!(clock(UNIX_EPOCH + OLDEST_DATE).level, Level::Ok);
    }

    #[cfg(unix)]
    #[test]
    fn i7_an_open_data_folder_is_found() {
        use std::os::unix::fs::PermissionsExt;
        let data = tempfile::tempdir().unwrap();
        let level = || folder(data.path())[0].level;
        let profile = data.path().join("default");
        std::fs::create_dir(&profile).unwrap();
        std::fs::write(profile.join("vault.age"), "x").unwrap();
        let set = |path: &Path, mode| {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        set(data.path(), 0o700);
        set(&profile, 0o700);
        set(&profile.join("vault.age"), 0o644);
        assert_eq!(level(), Level::Failure);
        set(&profile.join("vault.age"), 0o600);
        assert_eq!(level(), Level::Ok);
    }
}
