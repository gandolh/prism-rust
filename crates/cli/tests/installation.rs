//! Runs the built `prism-rust-cli installation`, and a launch as far as it goes without a game.

use std::fs;
use std::path::Path;
use std::process::Command;

struct Ran {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn run(folder: &Path, args: &[&str]) -> std::io::Result<Ran> {
    let output = Command::new(env!("CARGO_BIN_EXE_prism-rust-cli"))
        .arg("--data-dir")
        .arg(folder)
        .args(args)
        .output()?;
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).replace('\r', "");
    Ok(Ran {
        code: output.status.code(),
        stdout: text(&output.stdout),
        stderr: text(&output.stderr),
    })
}

#[test]
fn installations_are_made_listed_and_deleted() {
    let folder = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| run(folder.path(), args).unwrap();
    assert_eq!(
        run(&["installation", "list"]).stdout,
        "No installations yet.\n"
    );

    let old = [
        "installation",
        "create",
        "Old world",
        "--version",
        "1.20.1",
        "--memory",
        "3072",
    ];
    let old = run(&old);
    assert_eq!(old.code, Some(0), "{}", old.stderr);
    let (old_id, rest) = old.stdout.split_once("  ").unwrap();
    assert_eq!(rest, "Old world: Minecraft 1.20.1, 3072 MB\n");
    let new = run(&["installation", "create", "New: 26", "--version", "26.4.1"]).stdout;
    assert!(
        new.ends_with("  New: 26: Minecraft 26.4.1, the default memory\n"),
        "{new}"
    );
    for (loader, version, name) in [
        ("fabric", "0.20.1", "Fabric 0.20.1"),
        ("quilt", "0.30.1", "Quilt 0.30.1"),
        ("forge", "52.1.0", "Forge 52.1.0"),
        ("neoforge", "21.1.268", "NeoForge 21.1.268"),
    ] {
        let modded = [
            "installation",
            "create",
            "Mods",
            "--version",
            "1.21.1",
            "--loader",
            loader,
            "--loader-version",
            version,
        ];
        let modded = run(&modded);
        assert_eq!(modded.code, Some(0), "{}", modded.stderr);
        let (modded_id, rest) = modded.stdout.split_once("  ").unwrap();
        assert_eq!(
            rest,
            format!("Mods: Minecraft 1.21.1, {name}, the default memory\n")
        );
        assert_eq!(run(&["installation", "delete", modded_id]).code, Some(0));
    }
    assert!(!folder.path().join("meta").exists(), "nobody was asked");
    let alone = ["--version", "1.21.1", "--loader-version", "0.20.1"];
    let alone = run(&[&["installation", "create", "Mods"], &alone[..]].concat());
    assert_eq!(alone.code, Some(2), "a version of which loader?");
    let damaged = folder.path().join("installations/damaged");
    fs::create_dir(&damaged).unwrap();
    fs::write(damaged.join("installation.toml"), "=").unwrap();

    let listed = run(&["installation", "list"]).stdout;
    let broken = "damaged  This installation's settings file is damaged.\n";
    assert_eq!(listed, format!("{new}{}{broken}", old.stdout));

    assert_eq!(run(&["installation", "delete", old_id]).code, Some(0));
    assert_eq!(
        run(&["installation", "list"]).stdout,
        format!("{new}{broken}")
    );
    let again = run(&["installation", "delete", old_id]);
    assert_eq!(again.code, Some(1));
    let words = format!("There is no installation with the id {old_id}.\n");
    assert!(again.stderr.starts_with(&words), "{}", again.stderr);
}

#[test]
fn a_launch_takes_a_version_or_an_installation() {
    let folder = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| run(folder.path(), args).unwrap();
    let steve = ["launch", "--offline", "Steve"];
    let neither = run(&steve);
    assert_eq!(neither.code, Some(2));
    let both = run(&[&steve[..], &["1.20.1", "--installation", "1a2b3c4d"]].concat());
    assert_eq!(both.code, Some(2));

    let unknown = run(&[&steve[..], &["--installation", "1a2b3c4d"]].concat());
    assert_eq!(unknown.code, Some(1));
    let words = "There is no installation with the id 1a2b3c4d.\n";
    assert!(unknown.stderr.starts_with(words), "{}", unknown.stderr);
    assert!(
        !folder.path().join("meta").exists(),
        "nothing was downloaded"
    );
}
