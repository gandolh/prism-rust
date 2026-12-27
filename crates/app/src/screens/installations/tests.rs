use prism_rust_core::error::{Error, ErrorKind};
use prism_rust_core::installation::{InstallationStore, Unusable};
use prism_rust_core::paths::DataPaths;

use super::*;

/// Installations of these ids, names and versions, as core reads them from a disk.
pub fn entries(installations: &[(&str, &str, &str)]) -> Vec<Entry> {
    let folder = tempfile::tempdir().unwrap();
    let paths = DataPaths::current(Some(folder.path().to_owned())).unwrap();
    write(&paths, installations);
    let store = InstallationStore::new(&paths);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(store.list()).unwrap()
}

/// Puts them in a data folder. One without a version is damaged.
pub fn write(paths: &DataPaths, installations: &[(&str, &str, &str)]) {
    for (id, name, version) in installations {
        let own = paths.installations().join(id);
        std::fs::create_dir_all(&own).unwrap();
        let mut text = format!("name = \"{name}\"\nmemory_mb = 3072\n");
        if !version.is_empty() {
            text += &format!("[[components]]\nuid = \"net.minecraft\"\nversion = \"{version}\"\n");
        }
        std::fs::write(own.join("installation.toml"), text).unwrap();
    }
}

fn versions() -> Versions {
    let listed = |id: &str, snapshot| Listed {
        id: id.to_owned(),
        snapshot,
    };
    Versions {
        latest: "26.4.1".to_owned(),
        all: vec![
            listed("27w01a", true),
            listed("26.4.1", false),
            listed("26.4.1-rc-4", true),
            listed("1.20.1", false),
            listed("1.16.5", false),
        ],
    }
}

/// With the versions, 8 GB of memory, two installations and a damaged one.
fn ready() -> InstallationsScreen {
    let mut screen = InstallationsScreen::new();
    screen.handle(Event::Listed(Ok(entries(&[
        ("00000001", "Old world", "1.20.1"),
        ("00000002", "Preview", "26.4.1-rc-4"),
        ("0000000d", "", ""),
    ]))));
    screen.handle(Event::Versions(Ok(versions())));
    screen.handle(Event::Memory(8192));
    screen
}

fn editing(id: &str) -> InstallationsScreen {
    let mut screen = ready();
    screen.handle(Event::Edit(id.to_owned()));
    screen
}

fn failure() -> Failure {
    Failure::plain("It broke.")
}

fn version_rows(screen: &InstallationsScreen) -> Vec<String> {
    let rows = screen.form().unwrap().versions();
    rows.into_iter().map(|row| row.id).collect()
}

#[test]
fn only_playable_versions_are_listed_with_snapshots_on_request() {
    let entry = |id: &str, kind: &str, released: &str| {
        format!(
            r#"{{"id": "{id}", "type": "{kind}", "url": "https://example.com/{id}.json",
                "time": "{released}", "releaseTime": "{released}",
                "sha1": "2e78ccd27d8b41f8450ba452a9d47689ee544578"}}"#
        )
    };
    let text = format!(
        r#"{{"latest": {{"release": "26.4.1", "snapshot": "27w01a"}}, "versions": [{}, {}, {}]}}"#,
        entry("27w01a", "snapshot", "2026-12-26T00:00:00+00:00"),
        entry("26.4.1", "release", "2026-12-17T00:00:00+00:00"),
        entry("b1.7.3", "old_beta", "2011-07-07T22:00:00+00:00"),
    );
    let manifest: VersionManifest = serde_json::from_str(&text).unwrap();
    let mut screen = InstallationsScreen::new();
    screen.handle(Event::Versions(Ok(manifest.into())));
    screen.handle(Event::Listed(Ok(vec![])));
    screen.handle(Event::New);
    assert_eq!(version_rows(&screen), ["26.4.1"]);
    screen.handle(Event::ShowSnapshots(true));
    let snapshot = Choice::new("27w01a", "27w01a", "snapshot");
    let release = Choice::new("26.4.1", "26.4.1", "");
    assert_eq!(screen.form().unwrap().versions(), [snapshot, release]);
}

#[test]
fn the_list_says_what_each_one_is() {
    let screen = ready();
    let row = |id: &str, name: &str, note: &str, usable| Row {
        id: id.to_owned(),
        name: name.to_owned(),
        note: note.to_owned(),
        usable,
    };
    assert_eq!(
        screen.rows(),
        [
            row("00000001", "Old world", "Version 1.20.1, 3 GB", true),
            row("00000002", "Preview", "Version 26.4.1-rc-4, 3 GB", true),
            row(
                "0000000d",
                "This installation's settings file is damaged.",
                "Open its folder or delete it. Folder: 0000000d",
                false
            ),
        ]
    );
    assert_eq!(screen.in_their_place(), "");

    let mut screen = InstallationsScreen::new();
    assert_eq!(screen.in_their_place(), "Loading...");
    screen.handle(Event::Listed(Ok(vec![])));
    assert_eq!(screen.in_their_place(), "No installations yet.");
}

#[test]
fn every_reason_has_words() {
    let locked = Unusable::Unreadable(ErrorKind::FileInUse);
    for (why, words) in [
        (
            Unusable::Damaged,
            "This installation's settings file is damaged.",
        ),
        (
            Unusable::NewerVersion,
            "A newer version of Prism Rust made this installation.",
        ),
        (locked, ErrorKind::FileInUse.sentence()),
    ] {
        assert_eq!(
            messages::unusable(why),
            (words, "Open its folder or delete it.")
        );
    }
}

#[test]
fn a_new_one_is_the_latest_release_and_named_after_its_version() {
    let mut screen = ready();
    screen.handle(Event::New);
    let form = screen.form().unwrap();
    assert_eq!(
        (form.title(), form.name(), form.version()),
        ("New installation", "26.4.1", "26.4.1")
    );
    assert_eq!((form.version_warning(), form.memory().chosen), ("", 0));
    screen.handle(Event::PickVersion("1.16.5".to_owned()));
    assert_eq!(screen.form().unwrap().name(), "1.16.5");

    screen.handle(Event::Rename("  Survival ".to_owned()));
    screen.handle(Event::PickVersion("1.20.1".to_owned()));
    screen.handle(Event::PickMemory("4096".to_owned()));
    assert_eq!(screen.form().unwrap().name(), "  Survival ");
    let effect = screen.handle(Event::Save).unwrap();
    assert_eq!(
        effect,
        Effect::Save {
            id: None,
            name: "Survival".to_owned(),
            version: "1.20.1".to_owned(),
            memory_mb: Some(4096),
        }
    );
    // Once, until the worker is done.
    assert!(screen.is_busy() && !screen.form().unwrap().can_save());
    assert_eq!(screen.handle(Event::Save), None);
    screen.handle(Event::Done);
    assert!(screen.form().is_none() && screen.can_change());
}

#[test]
fn a_name_is_asked_for_before_anything_is_saved() {
    let mut screen = editing("00000001");
    screen.handle(Event::Rename("  ".to_owned()));
    assert_eq!(screen.handle(Event::Save), None);
    assert_eq!(
        screen.form().unwrap().problem(),
        "Give the installation a name."
    );
    screen.handle(Event::Rename("Newer world".to_owned()));
    assert_eq!(screen.form().unwrap().problem(), "");
    assert!(matches!(
        screen.handle(Event::Save),
        Some(Effect::Save { id: Some(id), name, .. }) if id == "00000001" && name == "Newer world"
    ));
}

#[test]
fn an_older_version_is_warned_of() {
    let mut screen = editing("00000001");
    let form = screen.form().unwrap();
    assert_eq!(
        (form.title(), form.name(), form.version()),
        ("Edit installation", "Old world", "1.20.1")
    );
    assert_eq!(form.memory().choices[form.memory().chosen].text, "3 GB");
    assert_eq!(form.version_warning(), "");
    screen.handle(Event::PickVersion("1.16.5".to_owned()));
    let warning = "Worlds opened in a newer version may not load in an older one. Back up your \
                   worlds first.";
    assert_eq!(screen.form().unwrap().version_warning(), warning);
    screen.handle(Event::PickVersion("26.4.1".to_owned()));
    assert_eq!(screen.form().unwrap().version_warning(), "");
}

#[test]
fn a_snapshot_it_has_is_shown_and_hiding_snapshots_goes_back() {
    let mut screen = editing("00000002");
    assert!(screen.form().unwrap().snapshots());
    assert_eq!(version_rows(&screen).len(), 5);
    screen.handle(Event::PickVersion("27w01a".to_owned()));
    screen.handle(Event::ShowSnapshots(false));
    assert_eq!(screen.form().unwrap().version(), "26.4.1-rc-4");

    screen.handle(Event::Leave);
    screen.handle(Event::New);
    screen.handle(Event::ShowSnapshots(true));
    screen.handle(Event::PickVersion("27w01a".to_owned()));
    screen.handle(Event::ShowSnapshots(false));
    assert_eq!(screen.form().unwrap().version(), "26.4.1");
}

#[test]
fn without_the_versions_a_new_one_waits_and_an_old_one_can_be_renamed() {
    let mut screen = InstallationsScreen::new();
    screen.handle(Event::Listed(Ok(entries(&[(
        "00000001",
        "Old world",
        "1.20.1",
    )]))));
    screen.handle(Event::New);
    assert_eq!(screen.form().unwrap().version_text(), "Loading versions...");
    screen.handle(Event::Versions(Err(failure())));
    let form = screen.form().unwrap();
    assert_eq!(form.version_text(), "No versions");
    assert_eq!(
        form.list_problem(),
        "Couldn't load the list of versions.\nIt broke."
    );
    assert!(!form.can_save() && !form.can_pick_version());

    screen.handle(Event::Leave);
    screen.handle(Event::Edit("00000001".to_owned()));
    let form = screen.form().unwrap();
    assert_eq!(form.version_text(), "1.20.1");
    assert!(form.can_save());

    assert_eq!(screen.handle(Event::Retry), Some(Effect::LoadVersions));
    assert_eq!(screen.handle(Event::Retry), None, "it is on its way");
    screen.handle(Event::Leave);
    screen.handle(Event::New);
    screen.handle(Event::Versions(Ok(versions())));
    let form = screen.form().unwrap();
    assert_eq!((form.version(), form.name()), ("26.4.1", "26.4.1"));
    assert!(form.can_save() && form.list_problem().is_empty());
}

#[test]
fn a_delete_is_asked_about_first() {
    let mut screen = ready();
    assert_eq!(screen.handle(Event::Delete), None);
    assert_eq!(screen.question(), "");
    screen.handle(Event::AskDelete("00000001".to_owned()));
    assert_eq!(
        screen.question(),
        "Delete Old world? Its worlds, mods and settings are deleted with it. This can't be undone."
    );
    assert!(!screen.can_change(), "nothing else while it is asked");
    screen.handle(Event::Keep);
    assert_eq!(screen.question(), "");
    assert_eq!(screen.handle(Event::Delete), None);

    screen.handle(Event::AskDelete("0000000d".to_owned()));
    assert!(screen.question().starts_with("Delete 0000000d? "));
    let effect = screen.handle(Event::Delete);
    assert_eq!(effect, Some(Effect::Delete("0000000d".to_owned())));
    assert!(screen.is_busy() && !screen.can_change());
    screen.handle(Event::Failed(failure()));
    assert_eq!(screen.problem(), Some(&failure()));
    assert!(screen.can_change());
}

#[test]
fn nothing_changes_while_a_game_is_being_started() {
    let mut screen = editing("00000001");
    screen.set_game_starts(true);
    assert_eq!(screen.handle(Event::Save), None);
    screen.handle(Event::Leave);
    screen.handle(Event::New);
    assert!(screen.form().is_none() && !screen.can_change());
    screen.set_game_starts(false);
    screen.handle(Event::AskDelete("00000001".to_owned()));
    screen.set_game_starts(true);
    assert_eq!(screen.handle(Event::Delete), None);
}

#[test]
fn a_damaged_one_opens_its_own_folder_and_cant_be_edited() {
    let mut screen = ready();
    for (id, game) in [("00000001", true), ("0000000d", false)] {
        let id = id.to_owned();
        let effect = screen.handle(Event::OpenFolder(id.clone()));
        assert_eq!(effect, Some(Effect::OpenFolder { id, game }));
    }
    screen.handle(Event::Edit("0000000d".to_owned()));
    assert!(screen.form().is_none());
}

#[test]
fn a_list_that_cant_be_read_says_why() {
    let mut screen = InstallationsScreen::new();
    let err = Error::new(ErrorKind::NoPermission, "installations");
    let failure = Failure::plain(err.sentence());
    screen.handle(Event::Listed(Err(failure.clone())));
    assert_eq!(screen.problem(), Some(&failure));
    assert_eq!(screen.in_their_place(), "");
}
