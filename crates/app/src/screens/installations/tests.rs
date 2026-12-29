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

/// Puts them in a data folder. One without a version is damaged, and "1.21.1 with Fabric 0.16.10" has
/// a loader, by the name players call it.
pub fn write(paths: &DataPaths, installations: &[(&str, &str, &str)]) {
    for (id, name, version) in installations {
        let folder = paths.installations().join(id);
        std::fs::create_dir_all(&folder).unwrap();
        let mut text = format!("name = \"{name}\"\nmemory_mb = 3072\n");
        let (version, loader) = version.split_once(" with ").unwrap_or((version, ""));
        let (name, own) = loader.split_once(' ').unwrap_or_default();
        let kind = LoaderKind::ALL.into_iter().find(|kind| kind.name() == name);
        let uid = kind.map_or("", LoaderKind::uid);
        for (uid, version) in [("net.minecraft", version), (uid, own)] {
            if !version.is_empty() {
                text += &format!("[[components]]\nuid = \"{uid}\"\nversion = \"{version}\"\n");
            }
        }
        std::fs::write(folder.join("installation.toml"), text).unwrap();
    }
}

fn versions() -> Versions {
    let listed = |id: &str, snapshot| Listed {
        id: id.to_owned(),
        snapshot,
        loaders: [
            Some(LoaderKind::Fabric),
            Some(LoaderKind::Quilt),
            None,
            None,
        ],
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
            loader: None,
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

const FABRIC: &str = "net.fabricmc.fabric-loader";
const QUILT: &str = "org.quiltmc.quilt-loader";

/// What a loader's server answered for this version of the game.
fn answer(kind: LoaderKind, game: &str, versions: &[(&str, bool)]) -> Event {
    let versions = versions.iter().map(|(version, stable)| LoaderVersion {
        version: (*version).to_owned(),
        stable: *stable,
    });
    Event::LoaderVersions {
        kind,
        game: game.to_owned(),
        listed: Ok(versions.collect()),
    }
}

fn asks(kinds: &[LoaderKind], game: &str) -> Option<Effect> {
    Some(Effect::LoadLoaders {
        kinds: kinds.to_vec(),
        game: game.to_owned(),
    })
}

fn pick(uid: &str) -> Event {
    Event::PickLoader(uid.to_owned())
}

fn pick_version(version: &str) -> Event {
    Event::PickVersion(version.to_owned())
}

fn saved_loader(screen: &mut InstallationsScreen) -> Option<(LoaderKind, String)> {
    match screen.handle(Event::Save) {
        Some(Effect::Save { loader, .. }) => loader,
        other => panic!("{other:?}"),
    }
}

fn fabric(version: &str) -> Option<(LoaderKind, String)> {
    Some((LoaderKind::Fabric, version.to_owned()))
}

/// Text and note of each row.
fn read(rows: Vec<Choice>) -> Vec<(String, String)> {
    rows.into_iter().map(|row| (row.text, row.note)).collect()
}

fn words(rows: &[(&str, &str)]) -> Vec<(String, String)> {
    let words = rows.iter();
    words
        .map(|(text, note)| ((*text).to_owned(), (*note).to_owned()))
        .collect()
}

/// The lists are most of a megabyte, so a player who takes no loader costs none.
#[test]
fn there_is_no_loader_until_one_is_picked_and_the_lists_wait_for_the_picker() {
    let mut screen = ready();
    assert_eq!(screen.handle(Event::New), None);
    let form = screen.form().unwrap();
    assert_eq!((form.loader(), form.loader_text()), ("", "None"));
    assert!(form.can_save());
    assert_eq!(screen.handle(pick_version("1.20.1")), None);

    let both = [LoaderKind::Fabric, LoaderKind::Quilt];
    assert_eq!(screen.handle(Event::OpenLoaders), asks(&both, "1.20.1"));
    assert_eq!(
        read(screen.form().unwrap().loaders()),
        words(&[
            ("None", ""),
            ("Fabric", "Loading..."),
            ("Quilt", "Loading...")
        ])
    );
    assert_eq!(screen.handle(Event::OpenLoaders), None, "on their way");
    screen.handle(answer(both[0], "1.20.1", &[("0.20.1", true)]));
    screen.handle(answer(both[1], "1.20.1", &[]));
    let rows = screen.form().unwrap().loaders();
    assert_eq!(
        rows.iter().map(|row| row.blocked).collect::<Vec<_>>(),
        [false, false, true]
    );
    assert_eq!(
        read(rows),
        words(&[
            ("None", ""),
            ("Fabric", ""),
            ("Quilt", "not for this version")
        ])
    );
    // It can be read, not picked.
    assert_eq!(screen.handle(pick(QUILT)), None);
    assert_eq!(screen.form().unwrap().loader(), "");
    assert_eq!(saved_loader(&mut screen), None);
}

#[test]
fn a_version_of_the_game_offers_the_loaders_this_build_puts_on_it() {
    let list = include_str!("../../../../core/tests/fixtures/version_manifest_v2.json");
    let manifest: VersionManifest = serde_json::from_str(list).unwrap();
    let mut screen = InstallationsScreen::new();
    screen.handle(Event::Versions(Ok(manifest.into())));
    screen.handle(Event::Listed(Ok(vec![])));
    screen.handle(Event::New);
    let all = ["None", "Fabric", "Quilt", "Forge", "NeoForge"];
    for (version, offered) in [
        ("26.4.1", all.as_slice()),
        ("1.20.1", &all),
        ("1.18.2", &all[..4]),
        ("1.16.5", &all[..4]),
        ("1.13", &all[..4]),
        ("1.12.2", &all[..4]),
        ("1.7.10", &all[..4]),
    ] {
        screen.handle(pick_version(version));
        let rows = screen.form().unwrap().loaders();
        let names: Vec<_> = rows.iter().map(|row| &*row.text).collect();
        assert_eq!(names, offered, "{version}");
    }
}

/// Forge asks for it, and nobody else.
#[test]
fn the_way_to_forges_page_is_there_while_forge_is_picked() {
    let mut screen = ready();
    screen.handle(Event::New);
    let words = (
        "Forge is free and funded by its download page.",
        "Support Forge",
    );
    for (kind, note) in [
        (None, ("", "")),
        (Some(LoaderKind::Forge), words),
        (Some(LoaderKind::NeoForge), ("", "")),
        (Some(LoaderKind::Fabric), ("", "")),
    ] {
        screen.handle(pick(kind.map_or("", LoaderKind::uid)));
        assert_eq!(screen.form().unwrap().loader_note(), note, "{kind:?}");
    }
}

#[test]
fn a_picked_loader_gets_its_recommended_version_when_the_list_comes() {
    let mut screen = ready();
    screen.handle(Event::New);
    assert_eq!(
        screen.handle(pick(FABRIC)),
        asks(&[LoaderKind::Fabric], "26.4.1")
    );
    let form = screen.form().unwrap();
    assert_eq!(form.loader_version_text(), "Loading versions...");
    assert!(!form.can_save(), "of which version?");

    let listed = [
        ("0.21.0-beta.1", false),
        ("0.20.1", true),
        ("0.20.0", false),
    ];
    screen.handle(answer(LoaderKind::Fabric, "26.4.1", &listed));
    let form = screen.form().unwrap();
    assert_eq!((form.loader(), form.loader_text()), (FABRIC, "Fabric"));
    assert_eq!(form.loader_version_text(), "0.20.1");
    assert_eq!(
        read(form.loader_versions()),
        words(&[
            ("0.21.0-beta.1", "beta"),
            ("0.20.1", "recommended"),
            ("0.20.0", ""),
        ])
    );
    screen.handle(Event::PickLoaderVersion("0.20.0".to_owned()));
    screen.handle(Event::Rename("Mods".to_owned()));
    assert_eq!(saved_loader(&mut screen), fabric("0.20.0"));

    // With no finished one the newest beta is both.
    let mut screen = ready();
    screen.handle(Event::New);
    screen.handle(pick(QUILT));
    let betas = [("0.17.0-beta.4", false), ("0.17.0-beta.3", false)];
    screen.handle(answer(LoaderKind::Quilt, "26.4.1", &betas));
    let rows = read(screen.form().unwrap().loader_versions());
    let marked = words(&[
        ("0.17.0-beta.4", "recommended, beta"),
        ("0.17.0-beta.3", "beta"),
    ]);
    assert_eq!(rows, marked);
}

#[test]
fn another_version_of_the_game_starts_over_with_the_loaders_version() {
    let mut screen = ready();
    screen.handle(Event::New);
    screen.handle(pick(FABRIC));
    let two = [("0.20.1", true), ("0.20.0", false)];
    screen.handle(answer(LoaderKind::Fabric, "26.4.1", &two));
    screen.handle(Event::PickLoaderVersion("0.20.0".to_owned()));

    let effect = screen.handle(pick_version("1.20.1"));
    assert_eq!(effect, asks(&[LoaderKind::Fabric], "1.20.1"));
    assert!(!screen.form().unwrap().can_save());
    // The answer for a game that is no longer picked changes nothing.
    screen.handle(answer(LoaderKind::Fabric, "26.4.1", &two));
    assert_eq!(screen.form().unwrap().loader_version(), "");
    screen.handle(answer(LoaderKind::Fabric, "1.20.1", &two));
    assert_eq!(screen.form().unwrap().loader_version(), "0.20.1");

    screen.handle(pick_version("1.16.5"));
    screen.handle(answer(LoaderKind::Fabric, "1.16.5", &[]));
    let form = screen.form().unwrap();
    assert_eq!(
        form.loader_problem(),
        "Fabric has no version for Minecraft 1.16.5. Pick another Minecraft version or set the \
         loader to None."
    );
    assert_eq!(form.loader_version_text(), "No versions");
    assert!(!form.can_save() && !form.can_retry_loader());
    assert_eq!(screen.handle(Event::Save), None);
    screen.handle(pick(""));
    assert_eq!(screen.form().unwrap().loader_problem(), "");
    assert_eq!(saved_loader(&mut screen), None);
}

/// With one Fabric installation in the list.
fn modded() -> InstallationsScreen {
    let mut screen = ready();
    screen.handle(Event::Listed(Ok(entries(&[(
        "00000001",
        "Mods",
        "1.20.1 with Fabric 0.16.10",
    )]))));
    screen
}

#[test]
fn an_installation_keeps_its_loaders_version_until_something_changes() {
    let mut screen = modded();
    assert_eq!(
        screen.rows()[0].note,
        "Version 1.20.1, Fabric 0.16.10, 3 GB"
    );
    let effect = screen.handle(Event::Edit("00000001".to_owned()));
    assert_eq!(effect, asks(&[LoaderKind::Fabric], "1.20.1"));
    assert_eq!(screen.form().unwrap().loader_version_text(), "0.16.10");
    let newer = [("0.20.1", true), ("0.16.10", false)];
    screen.handle(answer(LoaderKind::Fabric, "1.20.1", &newer));
    assert_eq!(screen.form().unwrap().loader_version(), "0.16.10");

    screen.handle(pick_version("26.4.1"));
    screen.handle(answer(LoaderKind::Fabric, "26.4.1", &newer));
    assert_eq!(screen.form().unwrap().loader_version(), "0.20.1");
    screen.handle(pick_version("1.20.1"));
    assert_eq!(screen.form().unwrap().loader_version(), "0.16.10");

    screen.handle(pick(QUILT));
    screen.handle(answer(LoaderKind::Quilt, "1.20.1", &[("0.30.2", true)]));
    assert_eq!(screen.form().unwrap().loader_version(), "0.30.2");
    screen.handle(pick(FABRIC));
    assert_eq!(saved_loader(&mut screen), fabric("0.16.10"));
}

#[test]
fn a_list_that_cant_be_had_is_told_and_asked_for_again() {
    let unreachable = "Can't reach Fabric's server.";
    let failed = |game: &str| Event::LoaderVersions {
        kind: LoaderKind::Fabric,
        game: game.to_owned(),
        listed: Err(Failure::plain(unreachable)),
    };
    let mut screen = modded();
    screen.handle(Event::Edit("00000001".to_owned()));
    screen.handle(failed("1.20.1"));
    let form = screen.form().unwrap();
    assert_eq!(form.loader_problem(), unreachable);
    assert!(form.can_retry_loader());
    // What it has now needs no server.
    assert!(form.can_save());
    let again = asks(&[LoaderKind::Fabric], "1.20.1");
    assert_eq!(screen.handle(Event::RetryLoader), again);
    assert_eq!(screen.form().unwrap().loader_problem(), "");
    assert_eq!(screen.handle(Event::RetryLoader), None, "on its way");

    screen.handle(pick_version("26.4.1"));
    screen.handle(failed("26.4.1"));
    let form = screen.form().unwrap();
    assert_eq!(form.loader_version_text(), "No versions");
    assert!(!form.can_save());
    // Opening the picker asks again too.
    let both = [LoaderKind::Fabric, LoaderKind::Quilt];
    assert_eq!(screen.handle(Event::OpenLoaders), asks(&both, "26.4.1"));
}
