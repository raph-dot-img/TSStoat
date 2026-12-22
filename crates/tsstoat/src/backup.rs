//! `tsstoat backup export` and `tsstoat backup import`. They work without the
//! network. The passphrases come from the terminal, without echo, or from the
//! standard input, one on each line.

use std::fs::OpenOptions;
use std::io::{self, BufRead as _, IsTerminal as _, Write as _};
use std::path::Path;

use secrecy::SecretString;
use tss_core::offline::{Offline, OfflineError, same};
use tss_crypto::BackupTrust;
use tss_store::Profile;
use zeroize::Zeroizing;

use crate::texts::texts;

/// Larger than any real backup, and it still fits in memory.
const MAX_BACKUP: u64 = 1024 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Offline(#[from] OfflineError),
    #[error("the file cannot be written or read: {0}")]
    File(#[source] io::Error),
    #[error("no passphrase was given")]
    NoPassphrase,
    #[error("the two passphrases are different")]
    Different,
    #[error("the backup is too large")]
    TooLarge,
}

type Result<T> = std::result::Result<T, Error>;

fn line() -> Result<Zeroizing<String>> {
    let mut line = Zeroizing::new(String::new());
    let read = io::stdin().lock().read_line(&mut line);
    if read.map_err(|_| Error::NoPassphrase)? == 0 {
        return Err(Error::NoPassphrase);
    }
    let length = line.trim_end_matches(['\r', '\n']).len();
    line.truncate(length);
    Ok(line)
}

fn ask(question: &str) -> Result<SecretString> {
    let answer = match io::stdin().is_terminal() {
        true => rpassword::prompt_password(question)
            .map(Zeroizing::new)
            .map_err(|_| Error::NoPassphrase)?,
        false => line()?,
    };
    match answer.is_empty() {
        true => Err(Error::NoPassphrase),
        false => Ok(SecretString::from(answer.as_str())),
    }
}

/// Writes a backup in a new file, which only the user can read.
pub fn export(profile: &Profile, file: &Path) -> Result<()> {
    let texts = texts();
    let vault = Offline::open(profile, &ask(texts.vault_passphrase)?)?;
    let passphrase = ask(texts.backup_passphrase)?;
    // On a terminal, nobody sees a typing error.
    if io::stdin().is_terminal() && !same(&passphrase, &ask(texts.again)?) {
        return Err(Error::Different);
    }
    let backup = vault.export(&passphrase)?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut output = options.open(file).map_err(Error::File)?;
    output
        .write_all(&backup)
        .and_then(|()| output.sync_all())
        .map_err(Error::File)?;
    println!("{} {}", texts.backup_made, file.display());
    Ok(())
}

/// Shows what a backup holds, then replaces the new keys of this profile.
pub fn import(profile: &Profile, file: &Path, keep_devices: bool) -> Result<()> {
    let texts = texts();
    let size = std::fs::metadata(file).map_err(Error::File)?.len();
    if size > MAX_BACKUP {
        return Err(Error::TooLarge);
    }
    let backup = std::fs::read(file).map_err(Error::File)?;
    let vault = Offline::open(profile, &ask(texts.vault_passphrase)?)?;
    let passphrase = ask(texts.backup_passphrase)?;
    let summary = vault.inspect(&backup, &passphrase)?;
    println!(
        "{} {} · {}",
        texts.backup_account, summary.account.instance, summary.account.user
    );
    println!("{} {}", texts.backup_messages, summary.messages);
    if matches!(summary.trust, BackupTrust::SelfConsistentOnly) {
        println!("{}", texts.backup_unknown_key);
    }
    print!("{}", texts.type_yes_import);
    io::stdout().flush().map_err(Error::File)?;
    if line()?.trim() != texts.yes {
        println!("{}", texts.unchanged);
        return Ok(());
    }
    vault.import(&backup, &passphrase, keep_devices)?;
    println!("{}", texts.backup_restored);
    Ok(())
}
