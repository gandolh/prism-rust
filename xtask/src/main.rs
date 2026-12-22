//! The repo's own commands, run as `cargo xtask <command>`.

mod fixtures;

use std::env;
use std::ffi::OsString;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};

const USAGE: &str = "\
Usage: cargo xtask <command>

Commands:
  check      format, clippy, tests and cargo-deny: the gate before a commit that ends a brief
  fast       format and clippy only
  fixtures   record the metadata the tests read again, from the real servers";

const FMT: &[&str] = &["fmt", "--all", "--check"];
const CLIPPY: &[&str] = &[
    "clippy",
    "--workspace",
    "--all-targets",
    "--",
    "-D",
    "warnings",
];
const TEST: &[&str] = &["test", "--workspace"];
const DENY: &[&str] = &["deny", "check"];

fn main() -> ExitCode {
    let command = env::args().nth(1);
    let result = match command.as_deref() {
        Some("check") => run_all(&[FMT, CLIPPY, TEST, DENY]),
        Some("fast") => run_all(&[FMT, CLIPPY]),
        Some("fixtures") => fixtures::record().map_err(|err| {
            eprintln!("{err:#}");
            ExitCode::FAILURE
        }),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(code) => code,
    }
}

/// Runs each cargo command in order and stops at the first failure, with its exit code.
fn run_all(steps: &[&[&str]]) -> Result<(), ExitCode> {
    for step in steps {
        if *step == DENY && !has_cargo_deny() {
            eprintln!("cargo-deny is missing. Install it with: cargo install --locked cargo-deny");
            return Err(ExitCode::FAILURE);
        }
        eprintln!("==> cargo {}", step.join(" "));
        let status = cargo().args(*step).status().map_err(|err| {
            eprintln!("cargo couldn't be started: {err}");
            ExitCode::FAILURE
        })?;
        if !status.success() {
            eprintln!("==> failed: cargo {}", step.join(" "));
            // No code means a signal ended it.
            let code = status.code().and_then(|code| u8::try_from(code).ok());
            return Err(code.map_or(ExitCode::FAILURE, ExitCode::from));
        }
    }
    Ok(())
}

fn has_cargo_deny() -> bool {
    cargo()
        .args(["deny", "--version"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// The cargo that started this xtask, so every step uses the pinned toolchain, in the repo's root,
/// because cargo-deny looks for `Cargo.toml` in the current folder only.
fn cargo() -> Command {
    let mut cargo = Command::new(env::var_os("CARGO").unwrap_or_else(|| OsString::from("cargo")));
    if let Some(xtask_dir) = env::var_os("CARGO_MANIFEST_DIR")
        && let Some(root) = Path::new(&xtask_dir).parent()
    {
        cargo.current_dir(root);
    }
    cargo
}
