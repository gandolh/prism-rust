//! The program itself, on Linux, where a test can give it a home of its own. It has no display here,
//! so nothing it does wrong can open a window.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use prism_rust_core::lock::DataLock;
use prism_rust_core::paths::DataPaths;

struct Home(tempfile::TempDir);

impl Home {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn start(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_prism-rust"))
            .args(args)
            .env("XDG_DATA_HOME", self.0.path().join("data"))
            .env("XDG_CACHE_HOME", self.0.path().join("cache"))
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("WAYLAND_SOCKET")
            .env_remove("PRISM_RUST_LOG")
            .output()
            .unwrap()
    }

    fn data(&self) -> PathBuf {
        self.0.path().join("data/prism-rust")
    }

    fn log(&self) -> String {
        let files = fs::read_dir(self.data().join("logs")).unwrap().flatten();
        files
            .map(|file| fs::read_to_string(file.path()).unwrap())
            .collect()
    }
}

fn is_empty(folder: &Path) -> bool {
    fs::read_dir(folder).unwrap().next().is_none()
}

#[test]
fn version_prints_one_line_and_touches_nothing() {
    let home = Home::new();
    let output = home.start(&["--renderer", "software", "--version"]);
    assert_eq!(output.status.code(), Some(0));
    let line = if cfg!(feature = "dev-offline") {
        "Prism Rust 0.1.0 (dev build)\n"
    } else {
        "Prism Rust 0.1.0\n"
    };
    assert_eq!(String::from_utf8(output.stdout).unwrap(), line);
    assert!(is_empty(home.0.path()));
}

#[test]
fn an_unknown_argument_is_refused_in_the_log_and_the_terminal() {
    let home = Home::new();
    // `--autoplay` itself is unknown outside a development build.
    let (args, problem): (&[&str], _) = if cfg!(feature = "dev-offline") {
        (&["--autoplay"], "--autoplay needs an installation")
    } else {
        (&["--autoplay", "Survival"], "unknown argument: --autoplay")
    };
    let output = home.start(args);
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8(output.stderr).unwrap().contains(problem));
    assert!(home.log().contains(problem));
}

#[test]
fn a_second_copy_ends_without_touching_the_first() {
    let home = Home::new();
    let paths = DataPaths::current(Some(home.data())).unwrap();
    paths.ensure().unwrap();
    let _first = DataLock::acquire(&paths).unwrap();
    let output = home.start(&[]);
    assert_eq!(output.status.code(), Some(1));
    assert!(home.log().contains("another copy holds"));
    assert!(!home.data().join("settings.toml").exists());
}

/// Only a failure of the GPU renderer is worth a second start.
#[test]
fn without_a_display_it_says_so_and_starts_once() {
    let home = Home::new();
    let output = home.start(&[]);
    assert_eq!(output.status.code(), Some(1));
    let log = home.log();
    assert!(log.contains("the window can't be shown"), "{log}");
    assert_eq!(log.matches(" started").count(), 1, "{log}");
    // The folder is free again.
    let paths = DataPaths::current(Some(home.data())).unwrap();
    assert!(DataLock::acquire(&paths).is_ok());
}
