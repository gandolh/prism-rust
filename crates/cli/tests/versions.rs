//! Runs the built `prism-rust-cli versions` with no network, on a list saved by an earlier run.

use std::fs;
use std::io;
use std::path::Path;
use std::process::{Command, Output};

const LIST: &str = include_str!("../../core/tests/fixtures/version_manifest_v2.json");

/// Port 9 is the discard service's. A proxy there is one that nobody answers from.
fn versions(folder: &Path, args: &[&str]) -> io::Result<Output> {
    Command::new(env!("CARGO_BIN_EXE_prism-rust-cli"))
        .env("HTTPS_PROXY", "http://127.0.0.1:9")
        .env_remove("https_proxy")
        .env_remove("NO_PROXY")
        .env_remove("no_proxy")
        .arg("--data-dir")
        .arg(folder)
        .arg("versions")
        .args(args)
        .output()
}

#[test]
fn a_saved_list_prints_with_a_warning_when_there_is_no_network() {
    let folder = tempfile::tempdir().unwrap();
    let meta = folder.path().join("meta");
    fs::create_dir(&meta).unwrap();
    fs::write(meta.join("version_manifest_v2.json"), LIST).unwrap();

    let ran = versions(folder.path(), &[]).unwrap();
    let stdout = String::from_utf8(ran.stdout).unwrap();
    let lines: Vec<&str> = stdout.lines().collect();
    // Which one is first changes when the list is recorded again.
    assert!(lines[0].ends_with("  release  playable"), "{}", lines[0]);
    assert!(lines.contains(&"26.4.1  release  playable"));
    assert!(lines.contains(&"1.12.2  release  playable"));
    assert_eq!(lines.last(), Some(&"1.7.10  release  playable"));
    assert!(lines.iter().all(|line| line.contains("  release  ")));

    let stderr = String::from_utf8(ran.stderr).unwrap();
    assert!(
        stderr.contains("using the saved copy of version_manifest_v2.json, which may be old"),
        "{stderr}"
    );
    assert!(stderr.starts_with("Prism Rust on "), "{stderr}");
    assert_eq!(ran.status.code(), Some(0));

    let ran = versions(folder.path(), &["--all"]).unwrap();
    let stdout = String::from_utf8(ran.stdout).unwrap();
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(lines.len() >= 936);
    assert!(lines.contains(&"1.14 Pre-Release 1  snapshot  playable"));
    assert!(lines.contains(&"1.7.9  release  not supported"));
    assert!(lines.contains(&"b1.7.3  old_beta  not supported"));
    assert_eq!(lines.last(), Some(&"rd-132211  old_alpha  not supported"));
}
