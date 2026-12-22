//! Build, verification and release tasks. Run with `cargo xtask <task>`.
#![forbid(unsafe_code)]

mod release;
mod scan;
mod tools;
mod ui;
mod verify;

use std::process::ExitCode;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

const USAGE: &str = "\
usage: cargo xtask <task>

  verify   run every check; the single gate of the project
  tools    build the official age and minisign tools for the tests
  scan     search tracked files for secrets and forbidden markers
  ui       build the browser interface into target/ui (--release for a small file)
  dist     build the program for this machine into target/dist, as in a release
  inventory
           write the licences and the SBOM into target/dist (needs cargo-cyclonedx)";

fn main() -> ExitCode {
    let task = std::env::args().nth(1);
    let result = match task.as_deref() {
        Some("verify") => verify::run(),
        Some("tools") => tools::install(),
        Some("scan") => scan::run().map(|report| println!("{report}")),
        Some("ui") => ui::build(std::env::args().any(|arg| arg == "--release"), &[]),
        Some("dist") => release::program(),
        Some("inventory") => release::inventory(),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

/// Root of the workspace, whatever the current directory is.
fn root() -> &'static std::path::Path {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest.parent().unwrap_or(manifest)
}
