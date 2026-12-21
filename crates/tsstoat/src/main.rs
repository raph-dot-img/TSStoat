//! Truly Safe Stoat: an unofficial Stoat client.
#![forbid(unsafe_code)]

mod doctor;
mod hardening;
mod release;
mod update;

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
        ["verify-release", file] => report(verify_release(file)),
        ["update", "check"] => report(update_check()),
        ["doctor"] => {
            if doctor::run(std::path::Path::new("/nonexistent")) {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        _ => {
            eprintln!("usage: tsstoat version");
            ExitCode::from(2)
        }
    }
}

fn report(result: Result<(), Box<dyn std::error::Error>>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn verify_release(file: &str) -> Result<(), Box<dyn std::error::Error>> {
    let (version, names) = release::verify_file(release::KEY, std::path::Path::new(file))?;
    println!("The signature is valid for version {version}.");
    for name in names {
        println!("ok {name}");
    }
    Ok(())
}

fn update_check() -> Result<(), Box<dyn std::error::Error>> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(update::check())?;
    Ok(())
}
