//! Truly Safe Stoat: an unofficial Stoat client.
#![forbid(unsafe_code)]

use std::process::ExitCode;
use std::sync::Arc;
use tss_store::Profile;
use tsstoat::backend::RealBackend;
use tsstoat::cli::{self, Action, Options};
use tsstoat::{hardening, paths, run};

#[tokio::main]
async fn start(options: &Options) -> Result<(), Box<dyn std::error::Error>> {
    let base = paths::base_directory().ok_or("the system gives no directory for the data")?;
    let profile = Profile::open(&base, &options.profile)?;
    let directory = profile.directory().to_owned();
    let backend = RealBackend::new(profile, &options.profile);
    run::run(Arc::new(backend), &directory, options).await?;
    Ok(())
}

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
        Some(Action::Run(options)) => match start(&options) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("tsstoat: {error}");
                ExitCode::FAILURE
            }
        },
        None => {
            eprintln!("{}", cli::USAGE);
            ExitCode::from(2)
        }
    }
}
