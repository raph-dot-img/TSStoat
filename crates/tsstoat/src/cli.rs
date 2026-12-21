//! Command line. No option takes a secret: other users can read the arguments
//! of a process.

pub const USAGE: &str = "\
usage: tsstoat [--no-open] [--profile <name>]
       tsstoat version

  --no-open          show the address of the interface, do not open a browser
  --profile <name>   use another profile (a-z, 0-9, - and _; default: default)";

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
    Version,
    Help,
}

/// Reads the arguments that follow the name of the program. `None` means that
/// they are wrong. The caller must not repeat them: a user can type a secret by
/// mistake, and a terminal can be recorded.
pub fn parse(arguments: impl IntoIterator<Item = String>) -> Option<Action> {
    let mut arguments = arguments.into_iter().peekable();
    let single = match arguments.peek().map(String::as_str) {
        Some("version" | "--version") => Some(Action::Version),
        Some("help" | "--help" | "-h") => Some(Action::Help),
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
            "run",
        ] {
            assert_eq!(read(line), None, "{line}");
        }
    }
}
