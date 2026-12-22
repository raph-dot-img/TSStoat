//! Command line. No option takes a secret: other users can read the arguments
//! of a process.

pub const USAGE: &str = "\
usage: tsstoat [--no-open] [--profile <name>]
       tsstoat backup export [--profile <name>] <file>
       tsstoat backup import [--profile <name>] [--keep-devices] <file>
       tsstoat verify-release <file>
       tsstoat update check
       tsstoat doctor
       tsstoat version

  backup export      write an encrypted backup in a new file
  backup import      restore a backup in a new profile that already signed in
  verify-release     check a published file, or all the files of SHA512SUMS
  update check       look for a new version, and ask before it replaces anything
  doctor             check this system; changes nothing and stays offline

  --no-open          show the address of the interface, do not open a browser
  --keep-devices     the devices of the backup still work: keep them
  --profile <name>   use another profile (a-z, 0-9, - and _; default: default)

The backup commands ask for the passphrases, or read them on the standard input,
one on each line: first the one of the vault, then the one of the backup.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub open_browser: bool,
    pub profile: String,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            open_browser: true,
            profile: "default".to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Run(Options),
    BackupExport {
        profile: String,
        file: String,
    },
    BackupImport {
        profile: String,
        file: String,
        keep_devices: bool,
    },
    /// Path of the file.
    VerifyRelease(String),
    UpdateCheck,
    Doctor,
    Version,
    Help,
}

/// Reads the arguments that follow the name of the program. `None` means that
/// they are wrong. The caller must not repeat them: a user can type a secret by
/// mistake, and a terminal can be recorded.
pub fn parse(arguments: impl IntoIterator<Item = String>) -> Option<Action> {
    let mut arguments = arguments.into_iter().peekable();
    if arguments.next_if(|word| word == "backup").is_some() {
        return parse_backup(arguments);
    }
    let single = match arguments.peek().map(String::as_str) {
        Some("version" | "--version") => Some(Action::Version),
        Some("help" | "--help" | "-h") => Some(Action::Help),
        Some("doctor") => Some(Action::Doctor),
        Some("update") => {
            arguments.next();
            arguments.peek().filter(|word| *word == "check")?;
            Some(Action::UpdateCheck)
        }
        Some("verify-release") => {
            arguments.next();
            Some(Action::VerifyRelease(arguments.peek()?.clone()))
        }
        _ => None,
    };
    if single.is_some() {
        arguments.next();
        return if arguments.next().is_none() {
            single
        } else {
            None
        };
    }
    let mut options = Options::default();
    let mut has_profile = false;
    while let Some(argument) = arguments.next() {
        let profile = match argument.as_str() {
            "--no-open" => {
                options.open_browser = false;
                continue;
            }
            "--profile" => arguments.next()?,
            other => other.strip_prefix("--profile=")?.to_owned(),
        };
        if has_profile {
            return None;
        }
        has_profile = true;
        options.profile = profile;
    }
    Some(Action::Run(options))
}

fn parse_backup(mut arguments: impl Iterator<Item = String>) -> Option<Action> {
    let import = match arguments.next()?.as_str() {
        "export" => false,
        "import" => true,
        _ => return None,
    };
    let (mut profile, mut file, mut keep_devices) = (None, None, false);
    while let Some(argument) = arguments.next() {
        let (place, value) = match argument.as_str() {
            "--keep-devices" if import && !keep_devices => {
                keep_devices = true;
                continue;
            }
            "--profile" => (&mut profile, arguments.next()?),
            other => match other.strip_prefix("--profile=") {
                Some(name) => (&mut profile, name.to_owned()),
                None if other.starts_with('-') => return None,
                None => (&mut file, argument),
            },
        };
        if place.replace(value).is_some() {
            return None;
        }
    }
    let profile = profile.unwrap_or_else(|| Options::default().profile);
    let file = file?;
    Some(if import {
        Action::BackupImport {
            profile,
            file,
            keep_devices,
        }
    } else {
        Action::BackupExport { profile, file }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &str) -> Option<Action> {
        parse(line.split_whitespace().map(str::to_owned))
    }

    #[test]
    fn options_are_read() {
        let run = |open_browser, profile: &str| {
            Some(Action::Run(Options {
                open_browser,
                profile: profile.to_owned(),
            }))
        };
        assert_eq!(read(""), run(true, "default"));
        assert_eq!(read("--no-open"), run(false, "default"));
        assert_eq!(read("--profile work --no-open"), run(false, "work"));
        assert_eq!(read("--profile=work"), run(true, "work"));
        assert_eq!(read("version"), Some(Action::Version));
        assert_eq!(read("--help"), Some(Action::Help));
        assert_eq!(read("doctor"), Some(Action::Doctor));
        assert_eq!(read("update check"), Some(Action::UpdateCheck));
        assert_eq!(
            read("verify-release SHA512SUMS"),
            Some(Action::VerifyRelease("SHA512SUMS".to_owned()))
        );
    }

    #[test]
    fn backup_commands_are_read() {
        let export = |profile: &str| {
            Some(Action::BackupExport {
                profile: profile.to_owned(),
                file: "a.age".to_owned(),
            })
        };
        assert_eq!(read("backup export a.age"), export("default"));
        assert_eq!(read("backup export --profile work a.age"), export("work"));
        assert_eq!(read("backup export a.age --profile=work"), export("work"));
        let import = |keep_devices| {
            Some(Action::BackupImport {
                profile: "default".to_owned(),
                file: "a.age".to_owned(),
                keep_devices,
            })
        };
        assert_eq!(read("backup import a.age"), import(false));
        assert_eq!(read("backup import --keep-devices a.age"), import(true));
    }

    #[test]
    fn wrong_lines_are_refused() {
        for line in [
            "--profile",
            "--profile a --profile b",
            "--port 80",
            "--host 0.0.0.0",
            "--passphrase x",
            "version now",
            "update",
            "update now",
            "update check now",
            "verify-release",
            "verify-release a b",
            "run",
            "backup",
            "backup export",
            "backup a.age",
            "backup export a b",
            "backup export --keep-devices a",
            "backup export --passphrase a",
            "backup import --profile a --profile b c",
        ] {
            assert_eq!(read(line), None, "{line}");
        }
    }
}
