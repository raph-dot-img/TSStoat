//! Attacks on the files of a profile, from outside the crate.
#![allow(clippy::unwrap_used)]

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};

use secrecy::SecretString;
use tss_store::{Batch, Database, Profile, Space};

const RATCHET: Space = Space::new("ratchet");
const MESSAGE: Space = Space::new("message");
const CHILD_BASE: &str = "TSS_STORE_CRASH_TEST_BASE";

fn passphrase() -> SecretString {
    SecretString::from("velours-cactus-orbite-lundi")
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|part| part == needle)
}

fn all_bytes(directory: &Path) -> Vec<u8> {
    let mut bytes = Vec::new();
    for file in std::fs::read_dir(directory).unwrap() {
        let file = file.unwrap();
        bytes.extend(file.file_name().into_encoded_bytes());
        // Windows lets nobody read the lock file while the program runs. It is empty.
        if file.file_name() == "lock" {
            assert_eq!(std::fs::metadata(file.path()).unwrap().len(), 0);
            continue;
        }
        bytes.extend(std::fs::read(file.path()).unwrap());
    }
    bytes
}

#[test]
fn i7_no_marker_reaches_the_disk() {
    let base = tempfile::tempdir().unwrap();
    let profile = Profile::open(base.path(), "a").unwrap();
    let mut database = profile.create(&passphrase()).unwrap();
    let markers: [&[u8]; 3] = [
        b"MARKER-GROUP-51f0",
        b"MARKER-KEY-82c4",
        b"MARKER-VALUE-9d3e",
    ];
    database
        .commit(
            Batch::new()
                .put_in_group(MESSAGE, markers[0], markers[1], markers[2])
                .put(RATCHET, markers[1], &markers[2].repeat(5_000)),
        )
        .unwrap();

    let check = |state: &str| {
        let bytes = all_bytes(profile.directory());
        assert!(contains(&bytes, b"message"), "the search itself must work");
        for marker in markers {
            let utf16: Vec<u8> = marker.iter().flat_map(|byte| [*byte, 0]).collect();
            assert!(!contains(&bytes, marker), "{state}");
            assert!(!contains(&bytes, &utf16), "{state}");
        }
        assert!(!contains(&bytes, b"velours"), "{state}");
    };
    check("open, with its journal");
    drop(database);
    check("closed");
}

/// The process dies at a random moment while it commits. Afterwards, the
/// ratchet and the messages agree, and nothing that was confirmed is lost.
#[test]
fn i8_a_killed_process_keeps_ratchet_and_messages_together() {
    if let Some(base) = std::env::var_os(CHILD_BASE) {
        commit_forever(Path::new(&base));
    }

    let base = tempfile::tempdir().unwrap();
    drop(
        Profile::open(base.path(), "a")
            .unwrap()
            .create(&passphrase())
            .unwrap(),
    );
    let mut previous = 0;
    for lines in [1, 7, 40] {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "--nocapture",
                "i8_a_killed_process_keeps_ratchet_and_messages_together",
            ])
            .env(CHILD_BASE, base.path())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let confirmed = output
            .lines()
            .map_while(Result::ok)
            .filter_map(|line| line.strip_prefix("committed ")?.parse::<u64>().ok())
            .take(lines)
            .last()
            .unwrap();
        child.kill().unwrap();
        child.wait().unwrap();

        let profile = Profile::open(base.path(), "a").unwrap();
        let database = profile.unlock(&passphrase()).unwrap();
        let ratchet = read_ratchet(&database);
        assert!(confirmed > previous);
        assert!(ratchet >= confirmed, "a confirmed commit was lost");
        let mut messages: Vec<u64> = database
            .group(MESSAGE, b"channel")
            .unwrap()
            .into_iter()
            .map(|entry| number(&entry.unwrap().key))
            .collect();
        messages.sort_unstable();
        assert_eq!(messages, (1..=ratchet).collect::<Vec<_>>());
        previous = ratchet;
    }
}

fn commit_forever(base: &Path) -> ! {
    let profile = Profile::open(base, "a").unwrap();
    let mut database = profile.unlock(&passphrase()).unwrap();
    let mut step = read_ratchet(&database);
    loop {
        step += 1;
        let key = step.to_be_bytes();
        database
            .commit(Batch::new().put(RATCHET, b"session", &key).put_in_group(
                MESSAGE,
                b"channel",
                &key,
                &[0x5a; 9_000],
            ))
            .unwrap();
        println!("\ncommitted {step}");
    }
}

fn read_ratchet(database: &Database) -> u64 {
    database
        .get(RATCHET, b"session")
        .unwrap()
        .map_or(0, |value| number(&value))
}

fn number(bytes: &[u8]) -> u64 {
    u64::from_be_bytes(bytes.try_into().unwrap())
}
