//! The repo's own commands, run as `cargo xtask <command>`.

mod dist;
mod fixtures;
mod icon;
mod win;

use std::env;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, ExitStatus, Stdio};

use anyhow::Context as _;

const USAGE: &str = "\
Usage: cargo xtask <command>

Commands:
  check      format, clippy, tests and cargo-deny: the gate before a commit that ends a brief
  fast       format and clippy only
  dist [--windows] [--linux]
             build what a player downloads into dist/, for both systems unless one is named
  fixtures   record the metadata the tests read again, from the real servers
  icon       draw the app's icon again
  win [--release] [--build-only] [--features <list>] <args>
             build for Windows from WSL and run the dev CLI there with these arguments; the
             features, separated by commas, are the app's
  win test [-p <package>] [<name>] [-- <test options>]
             run tests on Windows, the core's when no package is named";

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
/// The app again as a development build, whose code the steps above leave out.
const CLIPPY_DEV: &[&str] = &[
    "clippy",
    "-p",
    "prism-rust",
    "--features",
    "dev-offline",
    "--all-targets",
    "--",
    "-D",
    "warnings",
];
const TEST_DEV: &[&str] = &["test", "-p", "prism-rust", "--features", "dev-offline"];
const DENY: &[&str] = &["deny", "check"];

fn main() -> ExitCode {
    let args: Vec<OsString> = env::args_os().skip(1).collect();
    let rest = args.get(1..).unwrap_or_default();
    let result = match args.first().and_then(|command| command.to_str()) {
        Some("check") => run_all(&[FMT, CLIPPY, CLIPPY_DEV, TEST, TEST_DEV, DENY]),
        Some("fast") => run_all(&[FMT, CLIPPY]),
        Some("dist") => dist::run(rest).map_err(report),
        Some("fixtures") => fixtures::record().map_err(report),
        Some("icon") => icon::write().map_err(report),
        Some("win") => return win::run(rest).unwrap_or_else(report),
        Some("win-run") => return win::run_test_exe(rest).unwrap_or_else(report),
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
            return Err(exit_code(status));
        }
    }
    Ok(())
}

/// The program's own exit code. None means a signal ended it.
fn exit_code(status: ExitStatus) -> ExitCode {
    let code = status.code().and_then(|code| u8::try_from(code).ok());
    code.map_or(ExitCode::FAILURE, ExitCode::from)
}

fn report(err: anyhow::Error) -> ExitCode {
    eprintln!("{err:#}");
    ExitCode::FAILURE
}

fn has_cargo_deny() -> bool {
    cargo()
        .args(["deny", "--version"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// The repo's folder.
fn root() -> anyhow::Result<PathBuf> {
    let xtask = Path::new(env!("CARGO_MANIFEST_DIR"));
    Ok(xtask
        .parent()
        .context("xtask has no folder above it")?
        .to_owned())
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
