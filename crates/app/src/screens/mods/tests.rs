use prism_rust_core::installation::Entry;
use prism_rust_core::loader::LoaderKind;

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
