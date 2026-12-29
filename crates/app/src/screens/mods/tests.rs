use prism_rust_core::installation::Entry;
use prism_rust_core::loader::LoaderKind;
use prism_rust_core::modplatform::modrinth::{PlannedMod, Version};
use prism_rust_core::net::Url;
use prism_rust_core::net::download::Hash;

use super::*;
use crate::screens::installations::tests::entries;

fn installation(id: &str, version: &str) -> Installation {
    match entries(&[(id, "Survival", version)]).remove(0) {
        Entry::Ready(installation) => installation,
        unusable => panic!("{unusable:?}"),
    }
}

/// On, for Fabric, and it fits.
fn sodium(file: &str) -> ModInfo {
    ModInfo {
        file_name: file.to_owned(),
        mod_id: Some("sodium".to_owned()),
        name: "Sodium".to_owned(),
        version: Some("0.6".to_owned()),
        made_for: vec!["fabric"],
        fit: Fit::Yes,
        enabled: true,
    }
}

fn listed(id: &str, mods: &[ModInfo]) -> Event {
    Event::Listed {
        installation: id.to_owned(),
        mods: Ok(mods.to_vec()),
    }
}

fn switch(file: &str, on: bool) -> Event {
    Event::Switch {
        file: file.to_owned(),
        on,
    }
}

/// With an installation on Fabric and these files in it.
fn screen(files: &[&str]) -> ModsScreen {
    let mut screen = ModsScreen::default();
    screen.set_installation(Some(&installation("1", "1.21.1 with Fabric 0.16.10")));
    let mods: Vec<ModInfo> = files.iter().map(|file| sodium(file)).collect();
    screen.handle(listed("1", &mods));
    screen
}

/// What the screen wants changed, given back to it as done.
fn change(effect: Option<Effect>) -> Change {
    match effect {
        Some(Effect::Change(installation, change)) => {
            assert_eq!(installation.id, "1");
            change
        }
        other => panic!("no change: {other:?}"),
    }
}

fn ended(change: Change, ended: Result<Option<Question>, Failure>) -> Event {
    Event::Changed {
        installation: "1".to_owned(),
        change,
        ended,
    }
}

#[test]
fn the_page_reads_the_folder_of_the_installation_on_play() {
    let mut screen = ModsScreen::default();
    assert_eq!(screen.handle(Event::Open), None);
    assert_eq!(screen.in_their_place(), "No installations yet.");
    assert!(!screen.has_installation() && !screen.can_add());

    let fabric = installation("1", "1.21.1 with Fabric 0.16.10");
    assert!(screen.set_installation(Some(&fabric)));
    assert_eq!(screen.in_their_place(), "Loading...");
    for ask in [Event::Open, Event::Refresh] {
        assert_eq!(screen.handle(ask), Some(Effect::Read(fabric.clone())));
    }
    assert!(!screen.can_change(), "nothing is read yet");
    screen.handle(listed("1", &[]));
    assert_eq!(screen.in_their_place(), "No mods yet. Add one from a file.");
    assert_eq!(screen.heading(), "Survival, 1.21.1, Fabric 0.16.10");
    assert_eq!(screen.no_loader(), "");

    assert!(!screen.set_installation(Some(&fabric)), "the same");
    let plain = installation("2", "1.21.1");
    assert!(screen.set_installation(Some(&plain)));
    screen.handle(listed("1", &[sodium("late.jar")]));
    assert_eq!(screen.rows(), [], "the other installation's");
    assert_eq!(screen.heading(), "Survival, 1.21.1");
    assert_eq!(
        screen.no_loader(),
        "This installation has no loader, so mods won't load. Edit it to add Fabric or Quilt."
    );
}

#[test]
fn a_row_says_what_the_mod_is_and_two_files_of_one_warn() {
    let mut screen = screen(&["sodium-0.5.jar", "sodium-0.6.jar"]);
    assert_eq!(
        screen.rows()[1],
        Row {
            file: "sodium-0.6.jar".to_owned(),
            name: "Sodium".to_owned(),
            version: "0.6".to_owned(),
            fit: "Fits".to_owned(),
            is_misfit: false,
            on: true,
            has_update: false,
        }
    );
    assert_eq!(
        screen.warnings(),
        ["Two files hold Sodium: sodium-0.5.jar and sodium-0.6.jar. Remove one."]
    );
    let forge = ModInfo {
        made_for: vec!["forge"],
        fit: Fit::No,
        ..sodium("a.jar")
    };
    screen.handle(listed("1", &[forge]));
    let row = screen.rows().remove(0);
    assert_eq!((&*row.fit, row.is_misfit), ("Made for Forge", true));
    assert_eq!(screen.warnings(), [""; 0]);
}

#[test]
fn a_switch_is_asked_for_once_and_play_waits_for_it() {
    let mut screen = screen(&["a.jar", "b.jar"]);
    let first = change(screen.handle(switch("a.jar", false)));
    assert_eq!(
        first,
        Change::Switch {
            file: "a.jar".to_owned(),
            on: false
        }
    );
    assert_eq!(screen.handle(switch("a.jar", false)), None, "twice");
    assert!(screen.can_change(), "the others wait for nothing");
    let second = change(screen.handle(switch("b.jar", false)));
    screen.handle(ended(first, Ok(None)));
    assert!(screen.is_busy());
    let words = Failure::plain("held");
    screen.handle(ended(second, Err(words.clone())));
    assert!(!screen.is_busy());
    assert_eq!(screen.problem(), Some(&words));
    assert!(screen.handle(switch("a.jar", false)).is_some());
    assert_eq!(screen.problem(), None, "of the change before");
}

#[test]
fn a_removal_is_asked() {
    let mut screen = screen(&["sodium-0.6.jar"]);
    let ask = || Event::AskRemove("sodium-0.6.jar".to_owned());
    assert_eq!(screen.handle(ask()), None);
    let asked = screen.question().unwrap();
    assert_eq!(
        asked.text,
        "Remove Sodium? The file sodium-0.6.jar is deleted."
    );
    assert_eq!(
        (asked.yes, asked.no, asked.deletes),
        ("Remove", "Keep", true)
    );
    assert_eq!(screen.handle(switch("sodium-0.6.jar", false)), None);
    assert_eq!(screen.handle(Event::No), None);
    assert!(screen.question().is_none());
    assert_eq!(screen.handle(Event::Yes), None, "nothing is asked");

    screen.handle(ask());
    let change = change(screen.handle(Event::Yes));
    assert_eq!(change, Change::Remove("sodium-0.6.jar".to_owned()));
    assert!(screen.question().is_none());
}

#[test]
fn a_picked_file_is_added_after_each_yes() {
    let mut screen = screen(&["sodium-0.5.jar"]);
    assert_eq!(screen.handle(Event::AddFromFile), Some(Effect::PickFile));
    assert_eq!(screen.handle(Event::AddFromFile), None, "one dialog");
    assert!(!screen.can_add());
    let source = PathBuf::from("/downloads/sodium-0.6.jar");
    let first = change(screen.handle(Event::Picked(Picked::File(source.clone()))));
    assert!(screen.can_add());
    assert_eq!(first.file(), "sodium-0.6.jar");

    let misfit = Question::Misfit {
        made_for: vec!["forge"],
        loader: Some(LoaderKind::Fabric),
    };
    screen.handle(ended(first, Ok(Some(misfit))));
    let asked = screen.question().unwrap();
    assert_eq!(
        asked.text,
        "This mod is made for Forge, and this installation uses Fabric. It won't load. Add anyway?"
    );
    assert_eq!((asked.yes, asked.no), ("Add anyway", "Cancel"));
    let second = change(screen.handle(Event::Yes));

    let replace = Question::Replace {
        name: "Sodium".to_owned(),
        old: vec!["sodium-0.5.jar".to_owned()],
        new: "sodium-0.6.jar".to_owned(),
    };
    screen.handle(ended(second, Ok(Some(replace))));
    let asked = screen.question().unwrap();
    assert_eq!(
        asked.text,
        "This installation already has Sodium (sodium-0.5.jar). Replace it with sodium-0.6.jar?"
    );
    assert_eq!((asked.yes, asked.no), ("Replace", "Cancel"));
    let third = change(screen.handle(Event::Yes));
    let allow = Allow {
        replace: true,
        misfit: true,
    };
    let old = Some("sodium-0.5.jar".to_owned());
    assert_eq!(third, Change::Add { source, allow, old });
    assert_eq!(third.file(), "sodium-0.5.jar", "it may be held");
}

#[test]
fn a_dialog_without_a_file_changes_nothing() {
    let mut screen = screen(&[]);
    for (picked, words) in [
        (Picked::Nothing, None),
        (
            Picked::NotOpened,
            Some(
                "Prism Rust can't open a file picker here. Use Open mods folder and copy the file \
                 in.",
            ),
        ),
    ] {
        assert_eq!(screen.handle(Event::AddFromFile), Some(Effect::PickFile));
        assert_eq!(screen.handle(Event::Picked(picked)), None);
        assert_eq!(screen.problem().map(|problem| &*problem.words), words);
        assert!(screen.can_add());
    }

    // Behind the dialog the player went to another installation.
    screen.handle(Event::AddFromFile);
    let other = installation("2", "1.21.1 with Fabric 0.16.10");
    screen.set_installation(Some(&other));
    let file = || Event::Picked(Picked::File(PathBuf::from("a.jar")));
    assert_eq!(screen.handle(file()), None);
    screen.handle(listed("2", &[]));
    assert!(screen.can_add());
}

#[test]
fn nothing_changes_while_the_game_starts() {
    let mut screen = screen(&["a.jar"]);
    screen.handle(Event::AddFromFile);
    assert!(screen.set_game_starts(true) && !screen.set_game_starts(true));
    assert!(!screen.can_change());
    let file = Event::Picked(Picked::File(PathBuf::from("b.jar")));
    for event in [
        switch("a.jar", false),
        Event::AskRemove("a.jar".to_owned()),
        Event::AddFromFile,
        file,
    ] {
        assert_eq!(screen.handle(event), None);
        assert!(screen.question().is_none());
    }
    assert_eq!(
        screen.problem().unwrap().words,
        "Close Minecraft first: mods can't change while it runs."
    );

    screen.set_game_starts(false);
    screen.handle(Event::AskRemove("a.jar".to_owned()));
    screen.set_game_starts(true);
    assert_eq!(screen.handle(Event::Yes), None);
}

#[test]
fn an_answer_for_another_installation_asks_nothing_here() {
    let mut screen = screen(&["a.jar"]);
    screen.handle(Event::AddFromFile);
    let picked = Event::Picked(Picked::File(PathBuf::from("a.jar")));
    let change = change(screen.handle(picked));
    let other = installation("2", "1.21.1");
    screen.set_installation(Some(&other));
    let question = Question::Misfit {
        made_for: vec!["forge"],
        loader: None,
    };
    screen.handle(ended(change, Ok(Some(question))));
    assert!(screen.question().is_none());
    assert!(!screen.is_busy());
}

#[test]
fn a_list_that_cant_be_read_says_why() {
    let mut screen = ModsScreen::default();
    screen.set_installation(Some(&installation("1", "1.21.1")));
    let failure = Failure::plain("not allowed");
    screen.handle(Event::Listed {
        installation: "1".to_owned(),
        mods: Err(failure.clone()),
    });
    assert_eq!(screen.problem(), Some(&failure));
    assert_eq!(screen.in_their_place(), "");
    assert!(!screen.can_change());
}

/// Of Sodium in this file, from 0.5.8 to 0.6.1, with new mods it needs.
pub fn update(file: &str, needs: &[&str]) -> Update {
    let planned = |title: &str, number: &str| PlannedMod {
        title: title.to_owned(),
        version: Version {
            version_number: number.to_owned(),
            ..Version::default()
        },
        file_name: format!("{}-{number}.jar", title.to_lowercase()),
        size: 1,
        url: Url::parse("https://cdn.modrinth.com/a.jar").unwrap(),
        sha512: Hash::Sha512([0; 64]),
    };
    Update {
        file: file.to_owned(),
        mod_name: "Sodium".to_owned(),
        from_version: "0.5.8".to_owned(),
        new: planned("Sodium", "0.6.1"),
        new_deps: needs.iter().map(|title| planned(title, "3")).collect(),
        switch_on: Vec::new(),
    }
}

fn checked(id: &str, updates: Vec<Update>) -> Event {
    Event::Checked {
        installation: id.to_owned(),
        checked: Ok(Checked {
            updates,
            known: 2,
            unknown: 1,
        }),
    }
}

/// With three files, of which Modrinth has a newer version for the first two.
fn screen_with_updates() -> ModsScreen {
    let mut screen = screen(&["a.jar", "b.jar", "own.jar"]);
    screen.handle(Event::CheckForUpdates);
    let updates = vec![update("a.jar", &[]), update("b.jar", &["Glass"])];
    screen.handle(checked("1", updates));
    screen
}

fn files_with_updates(screen: &ModsScreen) -> Vec<String> {
    let rows = screen.rows().into_iter();
    let rows = rows.filter(|row| row.has_update);
    rows.map(|row| row.file).collect()
}

#[test]
fn updates_are_looked_for_when_the_player_asks() {
    let mut screen = screen(&["a.jar", "b.jar", "own.jar"]);
    assert_eq!(screen.updates().line(), "");
    let asked = screen.handle(Event::CheckForUpdates);
    assert!(matches!(asked, Some(Effect::Check(one)) if one.id == "1"));
    assert_eq!(screen.updates().line(), "Checking for updates");
    assert_eq!(screen.handle(Event::CheckForUpdates), None, "once");
    screen.handle(checked("2", vec![update("a.jar", &[])]));
    assert!(!screen.can_check(), "that was for another installation");

    // The third one was removed meanwhile.
    let updates = ["a.jar", "b.jar", "gone.jar"].map(|file| update(file, &[]));
    screen.handle(checked("1", updates.to_vec()));
    assert_eq!(files_with_updates(&screen), ["a.jar", "b.jar"]);
    let versions: Vec<String> = screen.rows().into_iter().map(|row| row.version).collect();
    assert_eq!(versions, ["0.5.8 → 0.6.1", "0.5.8 → 0.6.1", "0.6"]);
    assert!(screen.can_check() && screen.can_update());

    // Without an answer the last one still holds.
    screen.handle(Event::CheckForUpdates);
    screen.handle(Event::Checked {
        installation: "1".to_owned(),
        checked: Err(Failure::plain("no way there")),
    });
    assert_eq!(screen.problem().unwrap().words, "no way there");
    assert_eq!(files_with_updates(&screen).len(), 2);
    assert!(screen.can_check());

    screen.set_installation(Some(&installation("2", "1.21.1 with Fabric 0.16.10")));
    screen.handle(listed("2", &[sodium("a.jar")]));
    assert_eq!(files_with_updates(&screen), [""; 0]);
}

#[test]
fn updates_need_mods_and_a_loader() {
    assert!(!screen(&[]).can_check());
    let mut plain = ModsScreen::default();
    plain.set_installation(Some(&installation("1", "1.21.1")));
    plain.handle(listed("1", &[sodium("a.jar")]));
    assert!(!plain.has_updates_line());
    assert_eq!(plain.handle(Event::CheckForUpdates), None);
}

#[test]
fn an_answer_holds_until_the_folder_changes() {
    let mut screen = screen_with_updates();
    let line = "2 updates found. 1 mod isn't from Modrinth, so it can't be checked.";
    assert_eq!(screen.updates().line(), line);
    let files = ["a.jar", "b.jar", "own.jar"];
    screen.handle(listed("1", &files.map(sodium)));
    assert_eq!(screen.updates().line(), line, "nothing is new");

    // One was replaced by hand, and what the other needs came with something else.
    let mut mods = [sodium("a.jar"), sodium("b.jar"), sodium("glass-3.jar")];
    mods[0].version = Some("0.7".to_owned());
    screen.handle(listed("1", &mods));
    assert_eq!(screen.updates().line(), "");
    assert_eq!(files_with_updates(&screen), ["b.jar"]);
    assert_eq!(screen.updates().found()[0].new_deps, []);
}

#[test]
fn one_mod_or_all_are_updated_after_a_question() {
    let mut screen = screen_with_updates();
    screen.handle(Event::AskUpdate("b.jar".to_owned()));
    assert_eq!(
        screen.question().unwrap().text,
        "Update Sodium 0.5.8 → 0.6.1?\n\nWill be added: Glass 3"
    );
    assert_eq!(screen.handle(Event::No), None);
    assert!(screen.question().is_none());
    screen.handle(Event::AskUpdate("own.jar".to_owned()));
    assert!(screen.question().is_none(), "it has none");

    screen.handle(Event::AskUpdateAll);
    let question = screen.question().unwrap();
    let ending = "If this installation came from a modpack, updating its mods can break it.";
    assert!(question.text.ends_with(ending), "{}", question.text);
    let Some(Effect::Update(installation, updates)) = screen.handle(Event::Yes) else {
        panic!("no update");
    };
    assert_eq!((&*installation.id, updates.len()), ("1", 2));

    // Until it is over nothing else changes the folder, and no game starts.
    assert!(screen.is_busy() && !screen.can_change() && !screen.can_install());
    assert_eq!(screen.handle(switch("a.jar", false)), None);
    assert_eq!(screen.handle(Event::CheckForUpdates), None);
    screen.handle(Event::Updating(Progress {
        files_done: 1,
        files_total: 2,
        ..Progress::default()
    }));
    assert_eq!(screen.updates().line(), "Updating 2 of 2 mods");
    assert_eq!(
        screen.handle(Event::CancelUpdate),
        Some(Effect::CancelUpdate)
    );
    assert_eq!(screen.handle(Event::CancelUpdate), None);

    let files = ["b.jar", "own.jar", "sodium-0.6.1.jar"];
    screen.handle(listed("1", &files.map(sodium)));
    screen.handle(Event::Updated {
        installation: "1".to_owned(),
        files: vec!["a.jar".to_owned()],
        said: "Updated 1 mod.".to_owned(),
        problem: None,
    });
    assert_eq!(screen.updates().line(), "Updated 1 mod.");
    assert_eq!(
        files_with_updates(&screen),
        ["b.jar"],
        "it can still be updated"
    );
    assert!(!screen.is_busy() && screen.can_change());
}

#[test]
fn a_file_that_keeps_its_name_and_its_words_is_updated_all_the_same() {
    let mut screen = screen_with_updates();
    screen.handle(Event::AskUpdate("a.jar".to_owned()));
    screen.handle(Event::Yes);
    screen.handle(listed("1", &["a.jar", "b.jar", "own.jar"].map(sodium)));
    screen.handle(Event::Updated {
        installation: "1".to_owned(),
        files: vec!["a.jar".to_owned()],
        said: String::new(),
        problem: None,
    });
    assert_eq!(files_with_updates(&screen), ["b.jar"]);
}

#[test]
fn an_update_waits_for_every_other_change() {
    let asks = |screen: &mut ModsScreen| {
        screen.handle(Event::AskUpdateAll);
        screen.question().is_some()
    };
    let mut screen = screen_with_updates();
    let on_its_way = change(screen.handle(switch("own.jar", false)));
    assert!(!asks(&mut screen));
    screen.handle(ended(on_its_way, Ok(None)));

    assert_eq!(screen.handle(Event::AddFromFile), Some(Effect::PickFile));
    assert!(!asks(&mut screen), "that file may come in the middle");
    screen.handle(Event::Picked(Picked::Nothing));

    screen.set_game_starts(true);
    assert!(!asks(&mut screen));
    screen.set_game_starts(false);
    assert!(asks(&mut screen));
    screen.set_game_starts(true);
    assert_eq!(screen.handle(Event::Yes), None);
}

#[test]
fn an_update_that_ends_after_the_page_moved_on_says_only_what_went_wrong() {
    let mut screen = screen_with_updates();
    screen.handle(Event::AskUpdateAll);
    screen.handle(Event::Yes);
    screen.set_installation(Some(&installation("2", "1.21.1 with Fabric 0.16.10")));
    screen.handle(listed("2", &[sodium("a.jar")]));
    assert!(screen.is_busy() && !screen.can_change());
    screen.handle(Event::Updated {
        installation: "1".to_owned(),
        files: vec!["a.jar".to_owned()],
        said: "Updated 1 mod.".to_owned(),
        problem: Some(Failure::plain("Sodium couldn't be updated.")),
    });
    assert_eq!(screen.updates().line(), "");
    assert_eq!(
        screen.problem().unwrap().words,
        "Sodium couldn't be updated."
    );
    assert!(screen.can_change());
}
