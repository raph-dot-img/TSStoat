//! Truly Safe Stoat: an unofficial Stoat client.
#![forbid(unsafe_code)]

use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use tss_store::Profile;
use tsstoat::backend::RealBackend;
use tsstoat::cli::{self, Action, Options};
use tsstoat::{backup, doctor, hardening, paths, release, run, update};

fn open(profile: &str) -> Result<Profile, Box<dyn std::error::Error>> {
    let base = paths::base_directory().ok_or("the system gives no directory for the data")?;
    Ok(Profile::open(&base, profile)?)
}

#[tokio::main]
async fn start(options: &Options) -> Result<(), Box<dyn std::error::Error>> {
    let profile = open(&options.profile)?;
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
        Some(Action::Run(options)) => report(start(&options)),
        Some(Action::BackupExport { profile, file }) => report(
            open(&profile).and_then(|profile| Ok(backup::export(&profile, Path::new(&file))?)),
        ),
        Some(Action::BackupImport {
            profile,
            file,
            keep_devices,
        }) => report(
            open(&profile)
                .and_then(|profile| Ok(backup::import(&profile, Path::new(&file), keep_devices)?)),
        ),
        Some(Action::VerifyRelease(file)) => report(verify_release(Path::new(&file))),
        Some(Action::UpdateCheck(route)) => report(update_check(route)),
        Some(Action::Doctor) => {
            if doctor::run(paths::base_directory().as_deref()) {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        None => {
            eprintln!("{}", cli::USAGE);
            ExitCode::from(2)
        }
    }
}

fn report(result: Result<(), Box<dyn std::error::Error>>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("tsstoat: {error}");
            ExitCode::FAILURE
        }
    }
}

fn verify_release(file: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let (version, names) = release::verify_file(release::KEY, file)?;
    println!("The signature is valid for version {version}.");
    for name in names {
        println!("ok {name}");
    }
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn update_check(route: cli::Route) -> Result<(), Box<dyn std::error::Error>> {
    Ok(update::check(route).await?)
}
