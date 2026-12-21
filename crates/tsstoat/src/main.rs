//! Truly Safe Stoat: an unofficial Stoat client.
#![forbid(unsafe_code)]

use std::process::ExitCode;
use tsstoat::cli::{self, Action};
use tsstoat::hardening;

fn main() -> ExitCode {
    // Before anything that can hold a secret.
    if let Err(error) = hardening::disable_core_dumps() {
        eprintln!("core dumps could not be disabled: {error}");
        return ExitCode::FAILURE;
    }
    // `std::env::args` panics if an argument is not Unicode.
    let arguments: Result<Vec<_>, _> = std::env::args_os()
        .skip(1)
        .map(std::ffi::OsString::into_string)
        .collect();
    match arguments.ok().and_then(cli::parse) {
        Some(Action::Version) => {
            println!("tsstoat {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some(Action::Help) => {
            println!("{}", cli::USAGE);
            ExitCode::SUCCESS
        }
        Some(Action::Run(_)) => {
            eprintln!("this development build cannot start the interface yet");
            ExitCode::FAILURE
        }
        None => {
            eprintln!("{}", cli::USAGE);
            ExitCode::from(2)
        }
    }
}
