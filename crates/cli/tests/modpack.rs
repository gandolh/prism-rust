//! Runs the built `prism-rust-cli modpack`, on files alone.
#![cfg(test)]

use std::fs;
use std::io::{Cursor, Write as _};
use std::process::Command;

use zip::ZipWriter;
use zip::write::SimpleFileOptions;

/// The file is read before anybody is asked for anything, so this needs no network.
#[test]
fn a_file_that_is_no_pack_makes_no_installation() {
    let folder = tempfile::tempdir().unwrap();
    let data = folder.path().join("data");
    let unfinished = data.join("installations/.pack-a1b2c3");
    fs::create_dir_all(unfinished.join("game")).unwrap();
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("manifest.json", SimpleFileOptions::default())
        .unwrap();
    zip.write_all(b"{}").unwrap();
    let file = folder.path().join("other.mrpack");
    fs::write(&file, zip.finish().unwrap().into_inner()).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_prism-rust-cli"))
        .arg("--data-dir")
        .arg(&data)
        .args(["modpack", "open"])
        .arg(&file)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let complaint = String::from_utf8(output.stderr).unwrap();
    let words = "This file isn't a Modrinth modpack Prism Rust can read.";
    assert!(complaint.starts_with(words), "{complaint}");
    let left = fs::read_dir(data.join("installations")).unwrap();
    assert_eq!(left.count(), 0, "an earlier start's leftovers are gone too");
}
