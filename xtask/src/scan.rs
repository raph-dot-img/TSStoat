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
    ("minisign encrypted ", "secret key"),
    ("minisign2 encrypted ", "secret key"),
];

/// Prefixes of keys and tokens. The documentation may name a prefix, so only a
/// prefix with a long value after it is a secret.
const SECRET_PREFIXES: &[(&str, &str)] =
    &[("AGE-SECRET-", "KEY-"), ("ghp", "_"), ("github", "_pat_")];
const SECRET_VALUE_LEN: usize = 20;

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

const PROOFS: &str = "docs/INVARIANTS.md";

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
    let mut code = String::new();
    for name in String::from_utf8(listing.stdout)?
        .split('\0')
        .filter(|name| !name.is_empty())
    {
        let path = root().join(name);
        if !path.is_file() {
            continue; // Deleted in the working tree.
        }
        count += 1;
        let bytes = std::fs::read(&path)?;
        let text = String::from_utf8_lossy(&bytes);
        problems.extend(check(name, &text));
        if Path::new(name).extension().is_some_and(|ext| ext == "rs") {
            code.push_str(&text);
        }
    }
    let proofs = std::fs::read_to_string(root().join(PROOFS))?;
    problems.extend(check_proofs(&proofs, &code));

    if problems.is_empty() {
        Ok(format!("{count} files scanned, no problem"))
    } else {
        Err(problems.join("\n").into())
    }
}

/// Each invariant has a section with a test that has its number, and each test that
/// the document names exists (SPEC.md, sections 4 and 15).
fn check_proofs(proofs: &str, code: &str) -> Vec<String> {
    let mut problems = Vec::new();
    for number in 1..=12 {
        let title = format!("I{number}. ");
        let section = proofs
            .split("\n## ")
            .find(|section| section.starts_with(&title));
        let prefix = format!("`i{number}_");
        if !section.is_some_and(|section| section.contains(&prefix)) {
            problems.push(format!("{PROOFS}: I{number} names no test"));
        }
    }
    for name in proofs.split('`').skip(1).step_by(2) {
        let is_test = name.starts_with('i') && name[1..].starts_with(|c: char| c.is_ascii_digit());
        if is_test && !code.contains(&format!("fn {name}(")) {
            problems.push(format!("{PROOFS}: the test `{name}` does not exist"));
        }
    }
    problems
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
        for (head, tail) in SECRET_PREFIXES {
            let value_is_long = |rest: &str| {
                rest.bytes()
                    .take_while(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
                    .count()
                    >= SECRET_VALUE_LEN
            };
            let prefix = format!("{head}{tail}");
            if line.split(&prefix).skip(1).any(value_is_long) {
                problems.push(format!("{name}:{}: possible secret `{prefix}`", number + 1));
            }
        }
    }

    let crate_root = name.ends_with("src/lib.rs") || name.ends_with("src/main.rs");
    if crate_root && !text.contains("#![forbid(unsafe_code)]") {
        problems.push(format!(
            "{name}: `#![forbid(unsafe_code)]` is missing (I11)"
        ));
    }

    let path = name;
    if name.ends_with("Cargo.toml") && name != "crates/tss-crypto/Cargo.toml" {
        let mut in_dependencies = false;
        for (number, line) in text.lines().enumerate() {
            if let Some(table) = line.trim().strip_prefix('[') {
                in_dependencies = table.contains("dependencies");
                // `[dependencies.age]` is the long form of the same thing.
                if let Some((_, name)) = table.trim_end_matches(']').rsplit_once("dependencies.")
                    && CRYPTO_ONLY.contains(&name)
                {
                    problems.push(format!(
                        "{path}:{}: only tss-crypto may depend on `{name}`",
                        number + 1
                    ));
                }
                continue;
            }
            if !in_dependencies {
                continue;
            }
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
        let prefix = format!("{}{}", "AGE-SECRET-", "KEY-");
        let key = format!("x = {prefix}{}", "Q".repeat(SECRET_VALUE_LEN));
        assert_eq!(check("notes.md", &key).len(), 1);
        assert!(check("notes.md", &format!("`{prefix}PQ-1…`")).is_empty());
        let pem = format!("{}{}", "-----BEGIN ", "PRIVATE KEY");
        assert_eq!(check("notes.md", &pem).len(), 1);
    }

    #[test]
    fn crypto_crates_are_reserved() {
        for line in ["age = \"0.13\"", "minisign.workspace = true"] {
            let text = format!("[dependencies]\n{line}");
            assert_eq!(check("crates/tss-core/Cargo.toml", &text).len(), 1);
            assert!(check("crates/tss-crypto/Cargo.toml", &text).is_empty());
        }
        for (text, problems) in [
            ("[dependencies.age]\nversion = \"0.13\"", 1),
            ("[dependencies]\nagent = \"1\"", 0),
            ("[profile.dev.package]\nminisign = { opt-level = 3 }", 0),
        ] {
            assert_eq!(check("Cargo.toml", text).len(), problems, "{text}");
        }
    }

    #[test]
    fn a_missing_proof_is_reported() {
        let section = |n: usize| format!("\n## I{n}. Title\n`i{n}_a_test`\n");
        let code: String = (1..=12).map(|n| format!("fn i{n}_a_test() {{}}")).collect();
        let proofs: String = (1..=12).map(section).collect();
        assert!(check_proofs(&proofs, &code).is_empty());
        assert_eq!(
            check_proofs(&proofs, &code.replace("i4_a", "i4_b")).len(),
            1
        );
        assert_eq!(
            check_proofs(&proofs.replace("`i7_a_test`", ""), &code).len(),
            1
        );
    }
}
