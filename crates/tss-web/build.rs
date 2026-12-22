//! Embeds the interface built by `cargo xtask ui`.
use std::fmt::Write as _;
use std::path::PathBuf;
use std::{env, fs, io};

const TYPES: [(&str, &str); 5] = [
    ("html", "text/html; charset=utf-8"),
    ("css", "text/css; charset=utf-8"),
    ("js", "text/javascript; charset=utf-8"),
    ("wasm", "application/wasm"),
    ("svg", "image/svg+xml"),
];

fn main() -> io::Result<()> {
    println!("cargo::rerun-if-env-changed=TSS_UI_DIST");
    let var = |name: &str| env::var_os(name).ok_or_else(|| io::Error::other(name.to_owned()));
    let dist = match env::var_os("TSS_UI_DIST") {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(var("CARGO_MANIFEST_DIR")?).join("../../target/ui"),
    };
    println!("cargo::rerun-if-changed={}", dist.display());

    let mut code = String::from("pub static ASSETS: &[Asset] = &[\n");
    if dist.join("index.html").is_file() {
        let mut files: Vec<PathBuf> = fs::read_dir(&dist)?
            .map(|entry| entry.map(|e| e.path()))
            .collect::<io::Result<_>>()?;
        files.sort();
        for file in files {
            println!("cargo::rerun-if-changed={}", file.display());
            let name = file
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| io::Error::other("file name"))?;
            let ext = name.rsplit('.').next().unwrap_or_default();
            let (_, mime) = TYPES
                .iter()
                .find(|(e, _)| *e == ext)
                .ok_or_else(|| io::Error::other(format!("unexpected file type: {name}")))?;
            let path = if name == "index.html" {
                "/".to_owned()
            } else {
                format!("/{name}")
            };
            let _ = writeln!(
                code,
                "Asset {{ path: {path:?}, mime: {mime:?}, bytes: include_bytes!({:?}) }},",
                fs::canonicalize(&file)?
            );
        }
    } else if env::var("PROFILE").as_deref() == Ok("release") {
        return Err(io::Error::other(format!(
            "the interface is not built: run `cargo xtask ui --release` first (looked in {})",
            dist.display()
        )));
    }
    code.push_str("];\n");
    fs::write(PathBuf::from(var("OUT_DIR")?).join("assets.rs"), code)
}
