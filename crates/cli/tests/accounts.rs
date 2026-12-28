//! Runs the built `prism-rust-cli accounts` on a computer without a password store: the address of
//! the desktop's message bus leads nowhere, so no developer's own store is touched.
#![cfg(test)]
#![cfg(target_os = "linux")]

use std::fs;
use std::path::Path;
use std::process::Command;

const NO_KEYRING: &str = "This computer has no password store, so Prism Rust can't remember your \
    sign-in. You'll sign in again next time you open it.\n";

struct Ran {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn accounts(folder: &Path, args: &[&str]) -> Ran {
    let output = Command::new(env!("CARGO_BIN_EXE_prism-rust-cli"))
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nowhere/bus")
        .arg("--data-dir")
        .arg(folder)
        .arg("accounts")
        .args(args)
        .output()
        .unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    Ran {
        code: output.status.code(),
        stdout: text(&output.stdout),
        stderr: text(&output.stderr),
    }
}

/// `Added <name> (<id>).`
fn id_in(added: &str) -> &str {
    let (_, rest) = added.split_once('(').unwrap();
    rest.split_once(')').unwrap().0
}

#[test]
fn accounts_are_added_chosen_listed_and_removed() {
    let folder = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| accounts(folder.path(), args);
    let nobody = run(&["list"]);
    assert_eq!(nobody.stdout, "No accounts yet.\n");
    assert!(nobody.stderr.contains(NO_KEYRING), "{}", nobody.stderr);

    let steve = run(&["add-offline", "Steve"]);
    assert_eq!(steve.code, Some(0), "{}", steve.stderr);
    let steve = id_in(&steve.stdout);
    assert_eq!(
        run(&["list"]).stdout,
        format!("* {steve}  Steve: offline\n")
    );

    let alex = run(&["add-offline", "Alex"]).stdout;
    let alex = id_in(&alex);
    run(&["use", alex]);
    assert_eq!(
        run(&["list"]).stdout,
        format!("  {steve}  Steve: offline\n* {alex}  Alex: offline\n")
    );

    run(&["remove", alex]);
    assert_eq!(
        run(&["list"]).stdout,
        format!("* {steve}  Steve: offline\n")
    );
    assert_eq!(run(&["remove", steve]).code, Some(0));
    assert_eq!(run(&["list"]).stdout, "No accounts yet.\n");
}

#[test]
fn a_microsoft_account_says_whether_it_owns_the_game_and_can_play() {
    let folder = tempfile::tempdir().unwrap();
    let file = r#"
        format_version = 1
        active = "0000000b"
        [[accounts]]
        id = "0000000a"
        kind = "microsoft"
        name = "Owner"
        uuid = "fa4e57e5-e000-4000-8000-00c0ffee0013"
        owns_game = true
        [[accounts]]
        id = "0000000b"
        kind = "microsoft"
        name = "Visitor"
        uuid = "fa4e57e5-e000-4000-8000-00c0ffee0014"
        owns_game = false
    "#;
    fs::write(folder.path().join("accounts.toml"), file).unwrap();
    assert_eq!(
        accounts(folder.path(), &["list"]).stdout,
        "  0000000a  Owner: Microsoft, owns Minecraft, sign in again\n\
         * 0000000b  Visitor: Microsoft, doesn't own Minecraft, sign in again\n"
    );
}

#[test]
fn a_removed_account_whose_sign_in_stays_behind_says_so() {
    let folder = tempfile::tempdir().unwrap();
    let file = r#"
        format_version = 1
        [[accounts]]
        id = "0000000a"
        kind = "microsoft"
        name = "Owner"
        uuid = "fa4e57e5-e000-4000-8000-00c0ffee0013"
        secret_parts = 2
    "#;
    fs::write(folder.path().join("accounts.toml"), file).unwrap();
    let removed = accounts(folder.path(), &["remove", "0000000a"]);
    assert_eq!(
        (removed.code, removed.stdout.as_str()),
        (Some(0), "Removed 0000000a.\n")
    );
    let words = "The account is removed, but its saved sign-in couldn't be deleted: no password \
        store answers on this computer now. If yours comes back, delete the PrismRust entries in \
        it.\n";
    assert!(removed.stderr.ends_with(words), "{}", removed.stderr);
    let list = accounts(folder.path(), &["list"]);
    assert_eq!(list.stdout, "No accounts yet.\n");
}

#[test]
fn what_cant_be_done_is_said_and_changes_nothing() {
    let folder = tempfile::tempdir().unwrap();
    for (args, words) in [
        (
            ["use", "1a2b3c4d"],
            "There is no account with the id 1a2b3c4d.\n",
        ),
        (
            ["remove", "1a2b3c4d"],
            "There is no account with the id 1a2b3c4d.\n",
        ),
        (
            ["add-offline", "no-way"],
            "A player name has 3 to 16 letters, digits or underscores.\n",
        ),
    ] {
        let ran = accounts(folder.path(), &args);
        assert_eq!((ran.code, ran.stdout.as_str()), (Some(1), ""), "{args:?}");
        assert!(ran.stderr.contains(words), "{}", ran.stderr);
    }
    assert!(!folder.path().join("accounts.toml").exists());

    let check = accounts(folder.path(), &["keyring-check"]);
    assert_eq!((check.code, check.stdout.as_str()), (Some(1), ""));
    assert!(check.stderr.starts_with(NO_KEYRING), "{}", check.stderr);
}
