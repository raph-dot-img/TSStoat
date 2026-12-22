//! End-to-end tests of the real binary.
//!
//! `cargo xtask verify` sets `TSSTOAT_BIN` to the release binary. Without it,
//! the tests use the binary that Cargo built for them.
#![allow(clippy::unwrap_used)]

use std::process::Command;

fn tsstoat() -> Command {
    let path =
        std::env::var_os("TSSTOAT_BIN").unwrap_or_else(|| env!("CARGO_BIN_EXE_tsstoat").into());
    Command::new(path)
}

#[test]
fn version_names_the_product_and_version() {
    let output = tsstoat().arg("version").output().unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim(),
        format!("tsstoat {}", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn unknown_command_fails() {
    let output = tsstoat().arg("no-such-command").output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
}

#[test]
fn the_test_key_is_not_accepted_by_the_program() {
    let list = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/fixtures/release-sha512/good/SHA512SUMS"
    );
    let output = tsstoat().args(["verify-release", list]).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(
        error.contains("not valid for the release key"),
        "unexpected error: {error}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn doctor_finds_a_data_folder_that_others_can_read() {
    use std::os::unix::fs::PermissionsExt;
    let base = tempfile::tempdir().unwrap();
    let doctor = || {
        let output = tsstoat()
            .arg("doctor")
            .env("XDG_DATA_HOME", base.path())
            .output()
            .unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        (output.status.code(), text)
    };
    let data = base.path().join("tsstoat");
    let (code, text) = doctor();
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("no data folder yet"), "{text}");
    assert!(!data.exists(), "doctor changes nothing");

    let set = |mode| std::fs::set_permissions(&data, PermissionsExt::from_mode(mode)).unwrap();
    std::fs::create_dir(&data).unwrap();
    set(0o700);
    assert_eq!(doctor().0, Some(0));
    set(0o755);
    let (code, text) = doctor();
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("FAIL    other users can read"), "{text}");
}
