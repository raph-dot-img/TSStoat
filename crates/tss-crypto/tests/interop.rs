//! Interoperability with the official `age` and `minisign` tools (SPEC 7.6 to 7.8).
//!
//! The tools come from the directory in `TSS_TOOLS`, or from `PATH`. They must know the
//! post-quantum types: `age` 1.3 and `minisign` 2.0. Without them the tests say so and
//! pass, unless `TSS_REQUIRE_TOOLS` is set. Set it in the CI.
#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use common::*;
use tss_crypto::wire::signing;
use tss_crypto::{files, minisign};

fn tool(name: &str, version_flag: &str, oldest: (u32, u32)) -> Option<PathBuf> {
    let from_env = std::env::var_os("TSS_TOOLS").map(PathBuf::from);
    let path = std::env::var_os("PATH").unwrap_or_default();
    let found = from_env
        .into_iter()
        .chain(std::env::split_paths(&path))
        .map(|dir| dir.join(name))
        .find(|file| file.is_file() && version(file, version_flag) >= Some(oldest));
    if found.is_none() {
        let problem = format!("{name} {}.{} or newer is not installed", oldest.0, oldest.1);
        assert!(std::env::var_os("TSS_REQUIRE_TOOLS").is_none(), "{problem}");
        eprintln!("NOT TESTED: {problem}");
    }
    found
}

/// Reads `v1.4.0` or `minisign 2.0`.
fn version(tool: &Path, flag: &str) -> Option<(u32, u32)> {
    let output = Command::new(tool).arg(flag).output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    let number = text.split_whitespace().last()?.trim_start_matches('v');
    let mut parts = number.split('.').map(|part| part.parse().ok());
    Some((parts.next()??, parts.next()??))
}

fn age(name: &str) -> Option<PathBuf> {
    tool(name, "--version", (1, 3))
}

fn minisign_tool() -> Option<PathBuf> {
    tool("minisign", "-v", (2, 0))
}

fn run(tool: &Path, args: &[&str], dir: &Path) -> Output {
    Command::new(tool)
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

#[test]
fn i1_the_age_tool_reads_our_files() {
    let Some(age) = age("age") else { return };
    let dir = tempfile::tempdir().unwrap();
    let data = b"a file for the official tool";
    let mut sealed = Vec::new();
    let secret = files::encrypt(&data[..], data.len() as u64, &mut sealed, 1 << 20).unwrap();
    fs::write(dir.path().join("file.age"), sealed).unwrap();
    fs::write(dir.path().join("key"), secret.identity.as_bytes()).unwrap();
    let output = run(&age, &["-d", "-i", "key", "file.age"], dir.path());
    assert!(output.status.success(), "{output:?}");
    // The rest is the padding.
    let (start, padding) = output.stdout.split_at(data.len());
    assert_eq!(start, data);
    assert!(padding.iter().all(|b| *b == 0));
}

#[test]
fn i1_we_read_the_files_of_the_age_tool() {
    let (Some(age), Some(keygen)) = (age("age"), age("age-keygen")) else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let output = run(&keygen, &["-pq", "-o", "key"], dir.path());
    assert!(output.status.success(), "{output:?}");
    let output = run(&keygen, &["-y", "key"], dir.path());
    let recipient = String::from_utf8(output.stdout).unwrap();
    // Our format: the data, then zero bytes.
    let mut data = b"from the official tool".to_vec();
    let size = data.len() as u64;
    data.resize(1_024, 0);
    fs::write(dir.path().join("plain"), &data).unwrap();
    let args = ["-r", recipient.trim(), "-o", "file.age", "plain"];
    let output = run(&age, &args, dir.path());
    assert!(output.status.success(), "{output:?}");

    let sealed = fs::read(dir.path().join("file.age")).unwrap();
    let identity = fs::read_to_string(dir.path().join("key")).unwrap();
    let identity = identity.lines().find(|l| !l.starts_with('#')).unwrap();
    let secret = files::FileSecret {
        identity: identity.to_owned().into(),
        sha256: <sha2::Sha256 as sha2::Digest>::digest(&sealed).into(),
        ciphertext_size: sealed.len() as u64,
        plaintext_size: size,
    };
    let mut out = Vec::new();
    files::decrypt(Cursor::new(sealed), &secret, &mut out).unwrap();
    assert_eq!(out, b"from the official tool");
}

/// Verifies with the official tool, and gives its answer.
fn official_verify(tool: &Path, dir: &Path, key: &[u8; 42], data: &[u8], sig: &str) -> Output {
    fs::write(dir.join("data"), data).unwrap();
    fs::write(dir.join("data.minisig"), sig).unwrap();
    fs::write(dir.join("key.pub"), minisign::public_key_text(key).unwrap()).unwrap();
    let args = ["-V", "-p", "key.pub", "-m", "data", "-x", "data.minisig"];
    run(tool, &args, dir)
}

#[test]
fn i1_the_minisign_tool_verifies_an_identity_document() {
    let Some(minisign) = minisign_tool() else {
        return;
    };
    let mut alice = TestDevice::new("ALICE");
    let signed = signed_offer(&alice.offer_to(&user("BOB"))).identity;
    let data = signing::message(signing::IDENTITY, &signed.document);
    let dir = tempfile::tempdir().unwrap();
    let check = |data: &[u8]| {
        let (key, signature) = (&signed.minisign_key, &signed.signature);
        official_verify(&minisign, dir.path(), key, data, signature)
    };
    let output = check(&data);
    assert!(output.status.success(), "{output:?}");
    assert!(!check(&signed.document).status.success());
}

#[test]
fn i1_we_verify_a_release_signed_by_the_minisign_tool() {
    let Some(minisign) = minisign_tool() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    // A key for this test only, without a password.
    let output = run(
        &minisign,
        &["-G", "-W", "-p", "key.pub", "-s", "key.sec"],
        dir.path(),
    );
    assert!(output.status.success(), "{output:?}");
    fs::write(dir.path().join("SHA256SUMS"), "abc  file\n").unwrap();
    let args = [
        "-S",
        "-s",
        "key.sec",
        "-m",
        "SHA256SUMS",
        "-x",
        "sig",
        "-t",
        "product=TSStoat version=1.2.3",
    ];
    let output = run(&minisign, &args, dir.path());
    assert!(output.status.success(), "{output:?}");
    let read = |name| fs::read_to_string(dir.path().join(name)).unwrap();
    let (key, signature) = (read("key.pub"), read("sig"));
    let verify = |sums: &[u8], product, version| {
        minisign::verify_release(&key, sums, &signature, product, version)
    };
    verify(b"abc  file\n", "TSStoat", "1.2.3").unwrap();
    assert!(verify(b"abd  file\n", "TSStoat", "1.2.3").is_err());
    assert!(verify(b"abc  file\n", "Other", "1.2.3").is_err());
    assert!(verify(b"abc  file\n", "TSStoat", "1.2.4").is_err());
}
