//! The launch file: a local page that sends the browser to the interface.
use crate::Launcher;
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

const PREFIX: &str = "open-";
const SUFFIX: &str = ".html";

/// Deletes the file when it is dropped. Keep it until the token is used or has
/// expired.
pub struct LaunchFile(PathBuf);

impl LaunchFile {
    /// Writes the file in `dir`, which must be private to the user. On Windows
    /// the file gets the ACL of `dir`.
    pub fn create(launcher: &Launcher, dir: &Path) -> io::Result<Self> {
        let url = launcher
            .one_time_url()
            .map_err(|_| io::Error::other("no random source"))?;
        let path = dir.join(format!("{PREFIX}{}{SUFFIX}", std::process::id()));
        // A file from an earlier process with the same number.
        match fs::remove_file(&path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        let mut options = OpenOptions::new();
        // `create_new` does not follow a link that someone put there.
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&path)?;
        let launch = Self(path);
        // The address holds only digits, letters, ':', '/', '.' and '#'.
        let page = Zeroizing::new(format!(
            "<!doctype html><meta charset=\"utf-8\"><meta name=\"referrer\" content=\"no-referrer\">\
             <meta http-equiv=\"refresh\" content=\"0;url={}\"><title>TSStoat</title>",
            *url
        ));
        file.write_all(page.as_bytes())?;
        file.sync_all()?;
        Ok(launch)
    }

    /// Deletes the files that a crash left in `dir`. Their tokens died with their
    /// program. Only one program at a time can use `dir`.
    pub fn delete_old(dir: &Path) -> io::Result<()> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let ours = name.to_str().is_some_and(|name| {
                name.strip_prefix(PREFIX)
                    .and_then(|name| name.strip_suffix(SUFFIX))
                    .is_some_and(|number| {
                        !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())
                    })
            });
            if ours {
                fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for LaunchFile {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_file(&self.0) {
            tracing::warn!(kind = ?error.kind(), "launch file not deleted");
        }
    }
}
