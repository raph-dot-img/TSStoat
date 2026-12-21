//! Place of the profiles on the disk.
use std::env;
use std::path::PathBuf;

/// Directory that holds all the profiles, or `None` if the system does not say
/// where the files of the user are.
pub fn base_directory() -> Option<PathBuf> {
    if cfg!(windows) {
        // Not the roaming directory: it can travel to other machines.
        absolute("LOCALAPPDATA").map(|dir| dir.join("TSStoat"))
    } else if cfg!(target_os = "macos") {
        absolute("HOME").map(|home| home.join("Library/Application Support/TSStoat"))
    } else {
        absolute("XDG_DATA_HOME")
            .or_else(|| absolute("HOME").map(|home| home.join(".local/share")))
            .map(|dir| dir.join("tsstoat"))
    }
}

/// A relative path would depend on the current directory. The XDG standard also
/// says to ignore it.
fn absolute(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}
