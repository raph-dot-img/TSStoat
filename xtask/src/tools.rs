//! Official command line tools for the interoperability tests. The product
//! never uses them.

use std::path::PathBuf;
use std::process::Command;

use crate::{Result, root};

const AGE_VERSION: &str = "v1.4.0";
/// The plugin reads a passphrase without a terminal.
const AGE_TOOLS: &[&str; 3] = &["age", "age-keygen", "age-plugin-batchpass"];
const MINISIGN_REPOSITORY: &str = "https://github.com/jedisct1/minisign";
/// Tag 2.0.1.
const MINISIGN_COMMIT: &str = "b9f8a1081cf14b19db99268af3a03288a9bd3f63";

pub fn directory() -> PathBuf {
    root().join("target/tools")
}

pub fn are_installed() -> bool {
    ["minisign"]
        .iter()
        .chain(AGE_TOOLS)
        .all(|name| directory().join(name).is_file())
}

/// Builds the pinned versions into `target/tools`. This needs git, Go, CMake
/// and libsodium.
pub fn install() -> Result<()> {
    let directory = directory();
    std::fs::create_dir_all(&directory)?;
    run(Command::new("go")
        .arg("install")
        .args(AGE_TOOLS.map(|name| format!("filippo.io/age/cmd/{name}@{AGE_VERSION}")))
        .env("GOBIN", &directory))?;

    let source = directory.join("minisign-source");
    if !source.is_dir() {
        run(Command::new("git")
            .args(["clone", "--quiet", MINISIGN_REPOSITORY])
            .arg(&source))?;
    }
    run(Command::new("git")
        .arg("-C")
        .arg(&source)
        .args(["checkout", "--quiet", MINISIGN_COMMIT]))?;
    let build = directory.join("minisign-build");
    run(Command::new("cmake")
        .args(["-DCMAKE_BUILD_TYPE=Release", "-S"])
        .arg(&source)
        .arg("-B")
        .arg(&build))?;
    run(Command::new("cmake").arg("--build").arg(&build))?;
    std::fs::copy(build.join("minisign"), directory.join("minisign"))?;
    println!("installed in {}", directory.display());
    Ok(())
}

fn run(command: &mut Command) -> Result<()> {
    let output = command.output()?;
    if output.status.success() {
        return Ok(());
    }
    Err(format!(
        "{command:?}\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
    .into())
}
