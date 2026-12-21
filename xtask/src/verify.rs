//! The single gate: `cargo xtask verify`.

use std::ffi::OsStr;
use std::process::Command;
use std::time::Instant;

use crate::{Result, root, scan, tools};

const PASS: &str = "TSSTOAT VERIFY: PASS";
const FAIL: &str = "TSSTOAT VERIFY: FAIL";

struct Step {
    name: &'static str,
    run: fn() -> Result<()>,
}

/// Checks that need no compilation. They run at the same time.
const LIGHT: &[Step] = &[
    Step {
        name: "format",
        run: || cargo(&["fmt", "--all", "--check"]),
    },
    Step {
        name: "cargo deny",
        run: || cargo(&["deny", "--log-level", "error", "check"]),
    },
    Step {
        name: "cargo audit",
        run: || cargo(&["audit", "--quiet"]),
    },
    Step {
        name: "secrets and forbidden markers",
        run: || scan::run().map(|_| ()),
    },
];

/// Checks that compile. Cargo locks the target directory, so they run in order.
const HEAVY: &[Step] = &[
    Step {
        name: "clippy",
        run: || {
            cargo(&[
                "clippy",
                "--locked",
                "--workspace",
                "--all-targets",
                "--quiet",
                "--",
                "-D",
                "warnings",
            ])
        },
    },
    Step {
        name: "clippy (interface, wasm32)",
        run: || {
            cargo(&[
                "clippy",
                "--locked",
                "--package",
                "tss-ui",
                "--target",
                "wasm32-unknown-unknown",
                "--quiet",
                "--",
                "-D",
                "warnings",
            ])
        },
    },
    Step {
        name: "tests",
        run: || {
            if !tools::are_installed() {
                return Err("run `cargo xtask tools` first".into());
            }
            // The interoperability tests then fail if a tool is missing.
            cargo_with_env(
                &["test", "--locked", "--workspace", "--quiet"],
                &[
                    ("TSS_TOOLS", tools::directory().as_os_str()),
                    ("TSS_REQUIRE_TOOLS", OsStr::new("1")),
                ],
            )
        },
    },
    Step {
        name: "interface build",
        run: || {
            cargo(&[
                "build",
                "--locked",
                "--release",
                "--package",
                "tss-ui",
                "--target",
                "wasm32-unknown-unknown",
                "--quiet",
            ])
        },
    },
    Step {
        name: "release binary",
        run: || {
            cargo(&[
                "build",
                "--locked",
                "--release",
                "--package",
                "tsstoat",
                "--quiet",
            ])
        },
    },
    Step {
        name: "end to end (release binary)",
        run: || {
            let binary = root()
                .join("target/release")
                .join(format!("tsstoat{}", std::env::consts::EXE_SUFFIX));
            cargo_with_env(
                &[
                    "test",
                    "--locked",
                    "--package",
                    "tsstoat",
                    "--test",
                    "e2e",
                    "--quiet",
                ],
                &[("TSSTOAT_BIN", binary.as_os_str())],
            )
        },
    },
];

pub fn run() -> Result<()> {
    let mut failed = Vec::new();

    std::thread::scope(|scope| {
        let running: Vec<_> = LIGHT
            .iter()
            .map(|step| (step.name, scope.spawn(|| timed(step))))
            .collect();
        for (name, handle) in running {
            if !handle.join().unwrap_or(false) {
                failed.push(name);
            }
        }
    });
    for step in HEAVY {
        if !timed(step) {
            failed.push(step.name);
        }
    }

    if failed.is_empty() {
        println!("{PASS}");
        Ok(())
    } else {
        Err(format!("failed: {}\n{FAIL}", failed.join(", ")).into())
    }
}

fn timed(step: &Step) -> bool {
    let start = Instant::now();
    let result = (step.run)();
    let seconds = start.elapsed().as_secs_f32();
    match result {
        Ok(()) => {
            println!("ok    {:<32} {seconds:6.1} s", step.name);
            true
        }
        Err(error) => {
            eprintln!("FAIL  {:<32} {seconds:6.1} s\n{error}", step.name);
            false
        }
    }
}

fn cargo(args: &[&str]) -> Result<()> {
    cargo_with_env(args, &[])
}

fn cargo_with_env(args: &[&str], env: &[(&str, &OsStr)]) -> Result<()> {
    let output = Command::new(env!("CARGO"))
        .args(args)
        .envs(env.iter().copied())
        .current_dir(root())
        .output()?;
    if output.status.success() {
        return Ok(());
    }
    Err(format!(
        "cargo {}\n{}{}",
        args.join(" "),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
    .into())
}
