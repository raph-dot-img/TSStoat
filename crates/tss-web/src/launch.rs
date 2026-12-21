//! The launch file: a local page that sends the browser to the interface.
use crate::Launcher;
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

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
        let path = dir.join(format!("open-{}.html", std::process::id()));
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
