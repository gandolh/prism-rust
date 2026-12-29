//! Runs the built `prism-rust-cli loaders` with Forge's lists saved and no network.
#![cfg(test)]

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

/// Port 9 is the discard service's. A proxy there is one that nobody answers from.
const NO_NETWORK: &str = "http://127.0.0.1:9";

fn loaders(folder: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_prism-rust-cli"))
        .env("HTTPS_PROXY", NO_NETWORK)
        .env("HTTP_PROXY", NO_NETWORK)
        .arg("--data-dir")
        .arg(folder)
        .arg("loaders")
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn a_saved_list_of_forges_versions_is_printed_with_the_recommended_one() {
    let folder = tempfile::tempdir().unwrap();
    let saved = folder.path().join("meta").join("forge");
    fs::create_dir_all(&saved).unwrap();
    let list = "<version>1.20.1-47.4.9</version><version>1.20.1-47.4.32</version>\
                <version>1.20.1-47.4.10</version><version>1.20-46.0.14</version>";
    fs::write(saved.join("maven-metadata.xml"), list).unwrap();
    let promotions = r#"{"promos": {"1.20.1-recommended": "47.4.10", "1.20.1-latest": "47.4.32"}}"#;
    fs::write(saved.join("promotions_slim.json"), promotions).unwrap();

    let ran = loaders(folder.path(), &["forge", "1.20.1"]);
    assert_eq!(ran.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&ran.stdout),
        "47.4.32\n47.4.10  recommended\n47.4.9\n"
    );
}

#[test]
fn only_a_loader_with_an_installer_can_be_installed_alone() {
    let folder = tempfile::tempdir().unwrap();
    let ran = loaders(folder.path(), &["install", "fabric", "1.20.1"]);
    assert_eq!(ran.status.code(), Some(2));
    let printed = String::from_utf8_lossy(&ran.stderr);
    assert!(printed.contains("forge, neoforge"), "{printed}");
}
