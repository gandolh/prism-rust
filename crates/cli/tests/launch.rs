//! Runs the built `prism-rust-cli launch` as far as it goes without starting a game.

use std::process::Command;

#[test]
fn a_launch_without_an_offline_name_is_refused_before_anything_downloads() {
    let folder = tempfile::tempdir().unwrap();
    let ran = Command::new(env!("CARGO_BIN_EXE_prism-rust-cli"))
        .arg("--data-dir")
        .arg(folder.path())
        .args(["launch", "26.4.1"])
        .output()
        .unwrap();
    let stderr = String::from_utf8(ran.stderr).unwrap();
    assert_eq!(
        stderr.lines().next(),
        Some("Signing in comes in a later update; use --offline <name> for now.")
    );
    assert_eq!(ran.status.code(), Some(1));
    assert!(ran.stdout.is_empty());
    assert!(!folder.path().join("meta").exists());
}
