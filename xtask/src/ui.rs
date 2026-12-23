//! Builds the browser interface into `target/ui`, where `tss-web` embeds it.
//! ADR 0201 explains why Trunk is not used.
use crate::{Result, root};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use wasm_bindgen_cli_support::Bindgen;

const TARGET: &str = "wasm32-unknown-unknown";
const STATIC_FILES: [&str; 9] = [
    "index.html",
    "boot.js",
    "app.css",
    "icon.svg",
    "symbol.svg",
    "river-light.svg",
    "river-light-soft.svg",
    "river-dark.svg",
    "river-dark-soft.svg",
];

/// Ways to turn text into HTML or code. None of them may reach the page.
const FORBIDDEN_IN_JS: [&str; 8] = [
    "innerHTML",
    "outerHTML",
    "insertAdjacentHTML",
    "setHTMLUnsafe",
    "createContextualFragment",
    "document.write",
    "eval(",
    "new Function",
];

/// `release` optimises for size. Both forms put the files in `target/ui`.
/// `variables` are added to the environment of the compiler.
pub fn build(release: bool, variables: &[(&str, String)]) -> Result<()> {
    let target_dir = target_dir();
    let profile = if release { "ui" } else { "dev" };
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = Command::new(cargo)
        .current_dir(root())
        .args([
            "build",
            "--locked",
            "--package",
            "tss-ui",
            "--bin",
            "tss-ui",
        ])
        .args(["--target", TARGET, "--profile", profile])
        .envs(variables.iter().map(|(name, value)| (name, value)))
        .status()?;
    if !status.success() {
        return Err("tss-ui does not compile".into());
    }

    let wasm = target_dir
        .join(TARGET)
        .join(if release { "ui" } else { "debug" })
        .join("tss-ui.wasm");
    let mut output = Bindgen::new()
        .input_path(wasm)
        .out_name("app")
        .web(true)?
        .typescript(false)
        .remove_name_section(release)
        .remove_producers_section(release)
        .omit_default_module_path(true)
        .generate_output()?;
    check_js(output.js())?;

    // Everything is ready: only now replace the previous result.
    let dist = root().join("target/ui");
    if dist.exists() {
        fs::remove_dir_all(&dist)?;
    }
    fs::create_dir_all(&dist)?;
    output.emit(&dist)?;
    let source = root().join("crates/tss-ui/static");
    for file in STATIC_FILES {
        fs::copy(source.join(file), dist.join(file))?;
    }
    println!("interface built in {} ({profile})", dist.display());
    report_sizes(&dist)
}

pub fn target_dir() -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| root().join("target"), PathBuf::from)
}

fn check_js(js: &str) -> Result<()> {
    match FORBIDDEN_IN_JS.iter().find(|word| js.contains(**word)) {
        Some(word) => Err(format!(
            "the generated JavaScript contains `{word}`. Use the Leptos builder syntax, not `view!` (ADR 0202)"
        )
        .into()),
        None => Ok(()),
    }
}

fn report_sizes(dist: &Path) -> Result<()> {
    for entry in fs::read_dir(dist)? {
        let entry = entry?;
        println!(
            "  {:>9} {}",
            entry.metadata()?.len(),
            entry.file_name().to_string_lossy()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn injection_sinks_are_found_in_generated_js() {
        assert!(check_js("arg0.textContent = x;").is_ok());
        assert!(check_js("arg0.innerHTML = x;").is_err());
        assert!(check_js("new Function(x)").is_err());
    }

    #[test]
    fn static_page_has_no_inline_code_or_external_resource() {
        let html =
            fs::read_to_string(root().join("crates/tss-ui/static/index.html")).expect("index.html");
        for tag in html.split("<script").skip(1) {
            assert!(tag.contains("src=\"/"), "inline script");
            assert!(tag.contains("></script>"), "inline script");
        }
        for word in ["<style", " style=", "http:", "https:", "//", " on"] {
            assert!(!html.contains(word), "{word}");
        }
    }
}
