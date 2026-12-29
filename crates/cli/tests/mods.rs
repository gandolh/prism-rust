//! Runs the built `prism-rust-cli mods`.
#![cfg(test)]

use std::fs;
use std::io::{Cursor, Write as _};
use std::path::Path;
use std::process::Command;

use zip::ZipWriter;
use zip::write::SimpleFileOptions;

/// The exit code, what it printed, and what it complained.
fn run(folder: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_prism-rust-cli"))
        .arg("--data-dir")
        .arg(folder)
        .args(args)
        .output()
        .unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).replace('\r', "");
    (
        output.status.code(),
        text(&output.stdout),
        text(&output.stderr),
    )
}

fn jar(file: &str, text: &str) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file(file, SimpleFileOptions::default()).unwrap();
    zip.write_all(text.as_bytes()).unwrap();
    zip.finish().unwrap().into_inner()
}

#[test]
fn mods_are_added_listed_switched_and_removed() {
    let folder = tempfile::tempdir().unwrap();
    let data = folder.path().join("data");
    let run = |args: &[&str]| run(&data, args);
    let fabric = ["--loader", "fabric", "--loader-version", "0.20.1"];
    let create = ["installation", "create", "Mods", "--version", "1.21.1"];
    let (_, made, _) = run(&[&create[..], &fabric].concat());
    let (id, _) = made.split_once("  ").unwrap();
    let list = || run(&["mods", "list", id]).1;
    assert_eq!(list(), "No mods yet.\n");

    let source = |name: &str, bytes: Vec<u8>| {
        let path = folder.path().join(name);
        fs::write(&path, bytes).unwrap();
        path.into_os_string().into_string().unwrap()
    };
    let sodium = |version: &str| {
        let text = format!(r#"{{"id": "sodium", "name": "Sodium", "version": "{version}"}}"#);
        source(
            &format!("sodium-{version}.jar"),
            jar("fabric.mod.json", &text),
        )
    };
    let (old, new) = (sodium("0.5"), sodium("0.6"));
    let added = run(&["mods", "add", id, &old]);
    assert_eq!(added.1, "Added sodium-0.5.jar.\n", "{}", added.2);
    let (code, printed, asked) = run(&["mods", "add", id, &new]);
    assert_eq!((code, &*printed), (Some(1), ""));
    assert_eq!(
        asked,
        "This installation already has Sodium (sodium-0.5.jar). Replace it with sodium-0.6.jar?\n\
         Nothing was added. --replace is a yes.\n"
    );
    assert_eq!(run(&["mods", "add", id, &new, "--replace"]).0, Some(0));

    let forge = jar("mcmod.info", r#"[{"modid": "old", "name": "Old"}]"#);
    let forge = source("old.jar", forge);
    let (code, _, asked) = run(&["mods", "add", id, &forge]);
    assert_eq!(code, Some(1));
    assert!(asked.ends_with("Nothing was added. --anyway is a yes.\n"));
    assert_eq!(run(&["mods", "add", id, &forge, "--anyway"]).0, Some(0));

    let off = run(&["mods", "disable", id, "sodium-0.6.jar"]).1;
    assert_eq!(off, "Off: sodium-0.6.jar.disabled\n");
    assert_eq!(
        list(),
        "Old  unknown version  Made for Forge  on  old.jar\n\
         Sodium  0.6  Fits  off  sodium-0.6.jar.disabled\n"
    );
    let on = run(&["mods", "enable", id, "sodium-0.6.jar.disabled"]).1;
    assert_eq!(on, "On: sodium-0.6.jar\n");
    let mods = data.join("installations").join(id).join("minecraft/mods");
    fs::copy(&old, mods.join("sodium-0.5.jar")).unwrap();
    assert!(
        list().ends_with("Two files hold Sodium: sodium-0.5.jar and sodium-0.6.jar. Remove one.\n")
    );
    assert_eq!(
        run(&["mods", "remove", id, "old.jar"]).1,
        "Removed old.jar.\n"
    );
    let (code, _, refused) = run(&["mods", "remove", id, "old.jar"]);
    assert_eq!(code, Some(1));
    let words = "There is no mod file old.jar in this installation.\n";
    assert!(refused.starts_with(words), "{refused}");
}

#[test]
fn mods_need_a_loader_before_modrinth_is_asked() {
    let folder = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| run(folder.path(), args);
    let (_, made, _) = run(&["installation", "create", "Plain", "--version", "1.21.1"]);
    let (id, _) = made.split_once("  ").unwrap();
    let words = "Add a loader to this installation to use mods.";
    for args in [
        ["mods", "search", id, "lamps"],
        ["mods", "install", id, "lamps"],
    ] {
        let (code, printed, complaint) = run(&args);
        assert_eq!((code, &*printed), (Some(1), ""));
        assert!(complaint.contains(words), "{complaint}");
    }
    let mods = folder
        .path()
        .join("installations")
        .join(id)
        .join("minecraft/mods");
    assert!(!mods.exists());
}

#[test]
fn updates_are_asked_for_by_file_or_all_at_once() {
    let folder = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| run(folder.path(), args);
    let made = |name: &str, more: &[&str]| {
        let create = ["installation", "create", name, "--version", "1.21.1"];
        let (_, made, _) = run(&[&create[..], more].concat());
        made.split_once("  ").unwrap().0.to_owned()
    };
    let plain = made("Plain", &[]);
    for args in [
        &["mods", "updates", &plain][..],
        &["mods", "update", &plain, "--all"],
    ] {
        let (code, printed, complaint) = run(args);
        assert_eq!((code, &*printed), (Some(1), ""));
        let words = "Add a loader to this installation to use mods.";
        assert!(complaint.contains(words), "{complaint}");
    }

    // Without a mod there is nothing to ask Modrinth.
    let fabric = ["--loader", "fabric", "--loader-version", "0.20.1"];
    let modded = made("Modded", &fabric);
    let up_to_date = (Some(0), "Everything is up to date.\n".to_owned());
    for args in [
        &["mods", "updates", &modded][..],
        &["mods", "update", &modded, "--all"],
    ] {
        let (code, printed, complaint) = run(args);
        assert_eq!((code, printed), up_to_date, "{complaint}");
    }
    let (code, _, complaint) = run(&["mods", "update", &modded, "lamps.jar"]);
    assert_eq!(code, Some(1));
    assert_eq!(complaint, "There is no update for lamps.jar.\n");
    // Neither, and both.
    assert_eq!(run(&["mods", "update", &modded]).0, Some(2));
    assert_eq!(
        run(&["mods", "update", &modded, "a.jar", "--all"]).0,
        Some(2)
    );
}
