//! Searches tracked files for secrets, unfinished code and broken crate rules.

use std::path::Path;
use std::process::Command;

use crate::{Result, root};

/// Text that must appear in no tracked file. Each entry is split so that this
/// file does not match itself.
const SECRETS: &[(&str, &str)] = &[
    ("-----BEGIN ", "PRIVATE KEY"),
    ("-----BEGIN RSA ", "PRIVATE KEY"),
    ("-----BEGIN OPENSSH ", "PRIVATE KEY"),
    ("AGE-SECRET-", "KEY-"),
    ("minisign encrypted ", "secret key"),
    ("minisign2 encrypted ", "secret key"),
    ("ghp", "_"),
    ("github", "_pat_"),
];

/// Text that must not appear in our Rust code, tests included.
const MARKERS: &[(&str, &str)] = &[
    ("todo", "!("),
    ("unimplemented", "!("),
    ("#[ign", "ore"),
    ("TO", "DO"),
    ("FIX", "ME"),
    ("inner_", "html"),
    ("allow(unsafe", "_code)"),
];

/// Only `tss-crypto` may name these crates (SPEC.md, section 6).
const CRYPTO_ONLY: &[&str] = &["libsignal-protocol", "age", "minisign", "minisign-verify"];

pub fn run() -> Result<String> {
    let listing = Command::new("git")
        .args([
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])
        .current_dir(root())
        .output()?;
    if !listing.status.success() {
        return Err("git ls-files failed".into());
    }

    let mut problems = Vec::new();
    let mut count = 0_usize;
    for name in String::from_utf8(listing.stdout)?
        .split('\0')
        .filter(|name| !name.is_empty())
    {
        let path = root().join(name);
        if !path.is_file() {
            continue; // Deleted in the working tree.
        }
        count += 1;
        problems.extend(check(
            name,
            &String::from_utf8_lossy(&std::fs::read(&path)?),
        ));
    }

    if problems.is_empty() {
        Ok(format!("{count} files scanned, no problem"))
    } else {
        Err(problems.join("\n").into())
    }
}

fn check(name: &str, text: &str) -> Vec<String> {
    let mut problems = Vec::new();
    let rust = Path::new(name).extension().is_some_and(|ext| ext == "rs");

    for (number, line) in text.lines().enumerate() {
        let mut report = |list: &[(&str, &str)], kind: &str| {
            for (head, tail) in list {
                if line.contains(&format!("{head}{tail}")) {
                    problems.push(format!("{name}:{}: {kind} `{head}{tail}`", number + 1));
                }
            }
        };
        report(SECRETS, "possible secret");
        if rust {
            report(MARKERS, "forbidden marker");
        }
    }

    let crate_root = name.ends_with("src/lib.rs") || name.ends_with("src/main.rs");
    if crate_root && !text.contains("#![forbid(unsafe_code)]") {
        problems.push(format!(
            "{name}: `#![forbid(unsafe_code)]` is missing (I11)"
        ));
    }

    if name.ends_with("Cargo.toml") && name != "crates/tss-crypto/Cargo.toml" {
        for (number, line) in text.lines().enumerate() {
            let key = line
                .split(['=', '.'])
                .next()
                .unwrap_or_default()
                .trim()
                .trim_matches('"');
            if CRYPTO_ONLY.contains(&key) {
                problems.push(format!(
                    "{name}:{}: only tss-crypto may depend on `{key}`",
                    number + 1
                ));
            }
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: &str = "#![forbid(unsafe_code)]\n";

    #[test]
    fn clean_file_passes() {
        assert!(check("crates/a/src/lib.rs", ROOT).is_empty());
    }

    #[test]
    fn i11_crate_root_without_forbid_is_reported() {
        assert_eq!(check("crates/a/src/lib.rs", "fn a() {}").len(), 1);
        assert!(check("crates/a/src/other.rs", "fn a() {}").is_empty());
    }

    #[test]
    fn markers_are_reported_in_rust_only() {
        let text = format!("{}{}", "todo", "!()");
        assert_eq!(check("a.rs", &text).len(), 1);
        assert!(check("a.md", &text).is_empty());
    }

    #[test]
    fn secrets_are_reported_everywhere() {
        let text = format!("x = {}{}abc", "AGE-SECRET-", "KEY-");
        assert_eq!(check("notes.md", &text).len(), 1);
    }

    #[test]
    fn crypto_crates_are_reserved() {
        for line in ["age = \"0.13\"", "minisign.workspace = true"] {
            assert_eq!(check("crates/tss-core/Cargo.toml", line).len(), 1);
            assert!(check("crates/tss-crypto/Cargo.toml", line).is_empty());
        }
        assert!(check("crates/tss-core/Cargo.toml", "agent = \"1\"").is_empty());
    }
}
