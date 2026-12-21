//! Truly Safe Stoat: an unofficial Stoat client.
#![forbid(unsafe_code)]

mod hardening;

use std::process::ExitCode;

fn main() -> ExitCode {
    // Before anything that can hold a secret.
    if let Err(error) = hardening::disable_core_dumps() {
        eprintln!("core dumps could not be disabled: {error}");
        return ExitCode::FAILURE;
    }
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["version"] => {
            println!("tsstoat {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("usage: tsstoat version");
            ExitCode::from(2)
        }
    }
}
