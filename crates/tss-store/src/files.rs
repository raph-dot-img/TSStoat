//! Private files and directories.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;

use zeroize::Zeroizing;

/// Creates a directory that only the current user can open, or repairs the
/// rights of an existing one.
pub(crate) fn create_private_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path)?;
        if fs::symlink_metadata(path)?.file_type().is_symlink() {
            return Err(io::Error::other("the profile directory is a symbolic link"));
        }
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))
    }
    #[cfg(windows)]
    {
        fs::create_dir_all(path)?;
        restrict_acl(path)
    }
}

/// Removes inherited rights and keeps only the current user. The Windows API
/// for this is `unsafe`, so we call the system tool by its full path.
#[cfg(windows)]
fn restrict_acl(path: &Path) -> io::Result<()> {
    let missing = || io::Error::other("a Windows environment variable is missing");
    let root = std::env::var_os("SystemRoot").ok_or_else(missing)?;
    let domain = std::env::var("USERDOMAIN").map_err(|_| missing())?;
    let user = std::env::var("USERNAME").map_err(|_| missing())?;
    let output = std::process::Command::new(Path::new(&root).join("System32").join("icacls.exe"))
        .arg(path)
        .args(["/inheritance:r", "/grant:r"])
        .arg(format!("{domain}\\{user}:(OI)(CI)F"))
        .output()?;
    if output.status.success() {
        Ok(())
    } else {
        Err(io::Error::other(
            "the access rights could not be restricted",
        ))
    }
}

/// Opens a private file, and creates it if it does not exist.
pub(crate) fn open_private(path: &Path) -> io::Result<File> {
    let mut options = fs::OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let file = options.mode(0o600).open(path)?;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
        Ok(file)
    }
    #[cfg(windows)]
    options.open(path)
}

/// Replaces a file in one step: after a crash, the path has the old content or
/// the new content, never a mix.
pub(crate) fn write_atomic(path: &Path, content: &[u8]) -> io::Result<()> {
    let directory = path
        .parent()
        .ok_or_else(|| io::Error::other("the file has no parent directory"))?;
    // `tempfile` creates the file with mode 0600 on Unix.
    let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
    temporary.write_all(content)?;
    temporary.as_file().sync_all()?;
    temporary.persist(path).map_err(|error| error.error)?;
    sync_dir(directory)
}

#[cfg(unix)]
fn sync_dir(path: &Path) -> io::Result<()> {
    File::open(path)?.sync_all()
}

#[cfg(windows)]
fn sync_dir(_: &Path) -> io::Result<()> {
    Ok(()) // Windows cannot open a directory as a file.
}

/// Reads a file, and refuses one that is larger than `limit`.
pub(crate) fn read_bounded(path: &Path, limit: u64) -> io::Result<Option<Zeroizing<Vec<u8>>>> {
    let mut content = Zeroizing::new(Vec::new());
    File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut content)?;
    Ok((content.len() as u64 <= limit).then_some(content))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_write_replaces_and_leaves_no_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file");
        write_atomic(&path, b"one").unwrap();
        write_atomic(&path, b"two").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"two");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn bounded_read_refuses_a_large_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file");
        fs::write(&path, b"12345").unwrap();
        assert!(read_bounded(&path, 5).unwrap().is_some());
        assert!(read_bounded(&path, 4).unwrap().is_none());
    }

    #[cfg(unix)]
    #[test]
    fn rights_are_private_and_repaired() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        let base = tempfile::tempdir().unwrap();
        let dir = base.path().join("a/b");
        create_private_dir(&dir).unwrap();
        assert_eq!(mode(&dir), 0o700);
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        create_private_dir(&dir).unwrap();
        assert_eq!(mode(&dir), 0o700);

        let file = dir.join("f");
        fs::write(&file, b"x").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
        open_private(&file).unwrap();
        assert_eq!(mode(&file), 0o600);
        write_atomic(&file, b"y").unwrap();
        assert_eq!(mode(&file), 0o600);

        let link = base.path().join("link");
        std::os::unix::fs::symlink(&dir, &link).unwrap();
        assert!(create_private_dir(&link).is_err());
    }
}
