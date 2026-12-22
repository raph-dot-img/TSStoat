//! Files of a release. Nothing here publishes or signs: see `docs/RELEASING.md`.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use crate::{Result, root, ui};

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Oldest macOS that the program accepts. Without it, the value depends on the
/// machine that builds.
const MACOS: &str = "11.0";

/// Builds the program for this machine into `target/dist`, with the name that
/// it has in a release.
pub fn program() -> Result<()> {
    let compiler = output(Command::new("rustc").arg("-vV"))?;
    let field = |name: &str| {
        compiler
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .ok_or("unexpected answer from rustc")
    };
    let target = field("host: ")?;
    let variables = variables(field("commit-hash: ")?)?;
    ui::build(true, &variables)?;

    let mut rust_flags = OsString::from(value(&variables, "CARGO_ENCODED_RUSTFLAGS"));
    if target.ends_with("-msvc") {
        // No date in the program. The WebAssembly linker does not know this option.
        rust_flags.push("\x1f-Clink-arg=/Brepro");
    }
    // Cargo does not see that the date changed, and would keep an old one.
    let results = ui::target_dir().join(target).join("release");
    if results.exists() {
        fs::remove_dir_all(&results)?;
    }
    // An explicit target keeps the flags away from the build scripts.
    let status = Command::new(cargo())
        .current_dir(root())
        .args(["build", "--locked", "--release", "--package", "tsstoat"])
        .args(["--target", target])
        .envs(variables)
        .env("CARGO_ENCODED_RUSTFLAGS", rust_flags)
        .status()?;
    if !status.success() {
        return Err("tsstoat does not compile".into());
    }

    let extension = std::env::consts::EXE_SUFFIX;
    let built = results.join(format!("tsstoat{extension}"));
    let path = directory()?.join(format!("tsstoat-{VERSION}-{target}{extension}"));
    fs::copy(built, &path)?;
    println!("{}", path.display());
    Ok(())
}

/// Writes the licences and the lists of components into `target/dist`. They are
/// the same for all the targets. This needs `cargo-cyclonedx`.
pub fn inventory() -> Result<()> {
    let directory = directory()?;
    let licenses = directory.join(format!("tsstoat-{VERSION}-licenses.txt"));
    fs::write(&licenses, notices()?)?;
    println!("{}", licenses.display());
    // The toolchain has the licences of the standard library and of its packages.
    let sysroot = output(Command::new("rustc").args(["--print", "sysroot"]))?;
    let library = Path::new(sysroot.trim()).join("share/doc/rust/COPYRIGHT-library.html");
    let copy = directory.join(format!("tsstoat-{VERSION}-licenses-rust.html"));
    fs::copy(library, &copy)?;
    println!("{}", copy.display());
    for (package, name) in [("tsstoat", "sbom"), ("tss-ui", "sbom-interface")] {
        let path = directory.join(format!("tsstoat-{VERSION}-{name}.cdx.json"));
        fs::write(&path, components(package)?)?;
        println!("{}", path.display());
    }
    Ok(())
}

fn directory() -> Result<PathBuf> {
    let directory = root().join("target/dist");
    fs::create_dir_all(&directory)?;
    Ok(directory)
}

fn cargo() -> OsString {
    std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into())
}

fn output(command: &mut Command) -> Result<String> {
    let output = command.output()?;
    if output.status.success() {
        return Ok(String::from_utf8(output.stdout)?);
    }
    Err(format!("{command:?}\n{}", String::from_utf8_lossy(&output.stderr)).into())
}

type Variables = Vec<(&'static str, String)>;

fn value<'a>(variables: &'a Variables, name: &str) -> &'a str {
    variables
        .iter()
        .find(|(other, _)| *other == name)
        .map_or("", |(_, value)| value)
}

/// Environment that keeps the folders and the clock of this machine out of the
/// program. It also ignores the flags that the caller has.
fn variables(rust_commit: &str) -> Result<Variables> {
    let home = std::env::var_os("CARGO_HOME").map(PathBuf::from);
    let home = home
        .or_else(|| std::env::home_dir().map(|home| home.join(".cargo")))
        .ok_or("no Cargo folder")?;
    let sysroot = output(Command::new("rustc").args(["--print", "sysroot"]))?;
    let folders = [
        (root().to_owned(), "/tsstoat".to_owned()),
        (home, "/cargo".to_owned()),
        // The sources of the standard library, when the user has them.
        (
            Path::new(sysroot.trim()).join("lib/rustlib/src/rust"),
            format!("/rustc/{rust_commit}"),
        ),
    ];
    let flags = |option: &str, separator: &str| {
        folders
            .iter()
            .map(|(from, to)| format!("{option}={}={to}", from.display()))
            .collect::<Vec<_>>()
            .join(separator)
    };
    let date = output(
        Command::new("git")
            .args(["log", "-1", "--format=%ct"])
            .current_dir(root()),
    )?;
    let mut variables = vec![
        (
            "CARGO_ENCODED_RUSTFLAGS",
            flags("--remap-path-prefix", "\x1f"),
        ),
        ("SOURCE_DATE_EPOCH", date.trim().to_owned()),
        ("MACOSX_DEPLOYMENT_TARGET", MACOS.to_owned()),
        ("ZERO_AR_DATE", "1".to_owned()),
    ];
    // The compiler of Microsoft has no such option.
    if !cfg!(windows) {
        let has_space = |(from, _): &(PathBuf, String)| from.to_string_lossy().contains(' ');
        if folders.iter().any(has_space) {
            return Err(
                "the C compiler flags do not accept a folder with a space in its path".into(),
            );
        }
        for name in ["CFLAGS", "CXXFLAGS"] {
            variables.push((name, flags("-ffile-prefix-map", " ")));
        }
    }
    Ok(variables)
}

/// List of the components of one package, in the CycloneDX format.
fn components(package: &str) -> Result<String> {
    const NAME: &str = "tsstoat-inventory";
    let manifest = root().join("crates").join(package).join("Cargo.toml");
    let result = output(
        Command::new(cargo())
            .current_dir(root())
            .args(["cyclonedx", "--quiet", "--format", "json"])
            .args(["--spec-version", "1.5", "--target", "all"])
            .args(["--override-filename", NAME, "--manifest-path"])
            .arg(&manifest),
    );
    // The tool writes one file beside the manifest of each local package.
    let mut wanted = None;
    let mut folders = vec![root().join("xtask")];
    for entry in fs::read_dir(root().join("crates"))? {
        folders.push(entry?.path());
    }
    for folder in folders {
        let file = folder.join(format!("{NAME}.json"));
        if file.is_file() {
            if folder.ends_with(package) {
                wanted = Some(fs::read_to_string(&file)?);
            }
            fs::remove_file(file)?;
        }
    }
    result?;
    let text = wanted.ok_or("cargo-cyclonedx wrote no list")?;
    Ok(text.replace(&root().display().to_string(), "/tsstoat"))
}

/// Text of the licences of everything that the program and its interface contain.
fn notices() -> Result<String> {
    let tree = output(
        Command::new(cargo())
            .current_dir(root())
            .args(["tree", "--locked", "--edges", "normal", "--target", "all"])
            .args(["--prefix", "none", "--format", "{p}"])
            .args(["--package", "tsstoat", "--package", "tss-ui"]),
    )?;
    let used: BTreeSet<(&str, &str)> = tree
        .lines()
        .filter_map(|line| {
            let mut words = line.split(' ');
            Some((words.next()?, words.next()?.strip_prefix('v')?))
        })
        .collect();
    let metadata: Value =
        serde_json::from_str(&output(Command::new(cargo()).current_dir(root()).args([
            "metadata",
            "--locked",
            "--format-version",
            "1",
        ]))?)?;

    let mut summary = String::new();
    let mut texts: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for package in metadata["packages"].as_array().into_iter().flatten() {
        let field = |name: &str| package[name].as_str().unwrap_or_default();
        // A local package has no source: `LICENSE` covers it.
        if !used.contains(&(field("name"), field("version"))) || package["source"].is_null() {
            continue;
        }
        let name = format!("{} {}", field("name"), field("version"));
        let folder = Path::new(field("manifest_path"))
            .parent()
            .ok_or("a manifest has no folder")?;
        let mut files = Vec::new();
        license_files(folder, &mut files)?;
        // A package of a git repository often has its licence at the root.
        if files.is_empty() && field("source").starts_with("git+") {
            for parent in folder.ancestors().skip(1) {
                license_files_here(parent, &mut files)?;
                if !files.is_empty() || parent.join(".git").exists() {
                    break;
                }
            }
        }
        let mut note = String::new();
        if files.is_empty() {
            note.push_str(", the package contains no licence file");
            let authors = package["authors"].as_array().into_iter().flatten();
            for author in authors.filter_map(Value::as_str) {
                note.push_str("\n    ");
                note.push_str(author);
            }
        }
        summary.push_str(&format!(
            "{name}: {}{note}\n    {}\n",
            field("license"),
            field("repository")
        ));
        for file in files {
            let text = String::from_utf8_lossy(&fs::read(file)?).replace("\r\n", "\n");
            texts
                .entry(text.trim().to_owned())
                .or_default()
                .insert(name.clone());
        }
    }
    if texts.is_empty() {
        return Err("no licence was found".into());
    }

    let mut result = format!(
        "TSStoat {VERSION} is under the licence AGPL-3.0-only. It contains the packages\n\
         below and the standard library of Rust (tsstoat-{VERSION}-licenses-rust.html).\n\
         The repository of each package gives its source code.\n\n{summary}"
    );
    for (text, names) in texts {
        let names = names.into_iter().collect::<Vec<_>>().join(", ");
        result.push_str(&format!("\n{}\n{names}\n\n{text}\n", "=".repeat(80)));
    }
    Ok(result)
}

/// Also looks in the folders: some packages contain the sources of a C library.
fn license_files(folder: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    license_files_here(folder, files)?;
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            license_files(&entry.path(), files)?;
        }
    }
    Ok(())
}

fn license_files_here(folder: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    const CODE: [&str; 5] = ["rs", "py", "go", "c", "h"];
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_uppercase();
        let is_license = [
            "LICENSE",
            "LICENCE",
            "COPYING",
            "COPYRIGHT",
            "NOTICE",
            "UNLICENSE",
        ]
        .iter()
        .any(|start| name.starts_with(start));
        let is_code = path
            .extension()
            .is_some_and(|extension| CODE.iter().any(|code| extension == *code));
        if is_license && !is_code && entry.file_type()?.is_file() {
            files.push(path);
        }
    }
    Ok(())
}
