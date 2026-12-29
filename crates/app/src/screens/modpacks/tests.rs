use super::*;

fn hit(title: &str, versions: &[&str], categories: &[&str]) -> Hit {
    let owned = |all: &[&str]| all.iter().map(|one| (*one).to_owned()).collect();
    Hit {
        project_id: title.to_lowercase(),
        title: title.to_owned(),
        description: format!("{title} does\n  something."),
        author: "Someone".to_owned(),
        versions: owned(versions),
        categories: owned(categories),
        ..Hit::default()
    }
}

fn lamps() -> Hit {
    let versions = ["1.20.1", "1.21.1", "26.9.9"];
    hit("Lamps", &versions, &["adventure", "fabric", "quilt"])
}

fn page(text: &str, game: &str, offset: u64) -> Page {
    let game = Some(game.to_owned()).filter(|game| !game.is_empty());
    let text = text.to_owned();
    Page { text, game, offset }
}

fn found(page: Page, hits: &[Hit], total_hits: u64) -> Event {
    let hits = hits.to_vec();
    let found = Ok(SearchPage { hits, total_hits });
    Event::Found { page, found }
}

fn version(number: &str, version_type: VersionType, games: &[&str]) -> Version {
    Version {
        id: format!("id of {number}"),
        version_number: number.to_owned(),
        version_type,
        loaders: vec!["fabric".to_owned()],
        game_versions: games.iter().map(|game| (*game).to_owned()).collect(),
        ..Version::default()
    }
}

fn lost() -> Failure {
    Failure::plain("No way to Modrinth.")
}

/// Open, with these as the most downloaded ones.
fn open(hits: &[Hit]) -> ModpacksScreen {
    let mut screen = ModpacksScreen::default();
    let games = ["26.4.1", "1.21.1", "1.20.1"].map(str::to_owned).to_vec();
    screen.handle(Event::Games(games));
    let first = page("", "", 0);
    let effect = screen.handle(Event::Open);
    assert_eq!(effect, Some(Effect::Search(first.clone())));
    assert_eq!(screen.in_their_place(), "Searching Modrinth");
    screen.handle(found(first, hits, hits.len() as u64));
    screen
}

fn titles(screen: &ModpacksScreen) -> Vec<String> {
    screen.rows().into_iter().map(|row| row.title).collect()
}

fn install(title: &str) -> Event {
    Event::Install(title.to_lowercase())
}

fn list_others() -> Event {
    Event::PickVersion {
        project: "lamps".to_owned(),
        choice: OTHERS.to_owned(),
    }
}

#[test]
fn a_search_goes_out_when_the_typing_stops_and_the_last_one_counts() {
    let mut screen = open(&[lamps()]);
    for text in ["l", "la", " la "] {
        let effect = screen.handle(Event::Type(text.to_owned()));
        assert_eq!(effect, Some(Effect::WaitForMore));
    }
    let asked = page("la", "", 0);
    let effect = screen.handle(Event::StoppedTyping);
    assert_eq!(effect, Some(Effect::Search(asked.clone())));
    // Only a space was typed since.
    screen.handle(Event::Type("la".to_owned()));
    assert_eq!(screen.handle(Event::StoppedTyping), None);

    let effect = screen.handle(Event::PickGame("1.20.1".to_owned()));
    let newer = page("la", "1.20.1", 0);
    assert_eq!(effect, Some(Effect::Search(newer.clone())));
    let other = hit("Lava", &["1.20.1"], &["forge"]);
    screen.handle(found(asked, std::slice::from_ref(&other), 1));
    assert_eq!(titles(&screen), ["Lamps"], "that answer was too late");
    assert!(screen.is_searching());
    screen.handle(found(newer, &[other], 1));
    assert_eq!(titles(&screen), ["Lava"]);
    assert_eq!(screen.handle(Event::PickGame("1.20.1".to_owned())), None);
}

#[test]
fn a_row_says_who_made_it_and_what_it_is_for() {
    let nameless = hit("Plain", &["1.20.1"], &["adventure"]);
    let mut screen = open(&[lamps(), nameless]);
    let about = |screen: &ModpacksScreen| -> Vec<String> {
        screen.rows().into_iter().map(|row| row.about).collect()
    };
    // The newest that this build plays: nobody here knows 26.9.9.
    assert_eq!(
        about(&screen),
        [
            "by Someone, for Minecraft 1.21.1 with Fabric or Quilt",
            "by Someone, for Minecraft 1.20.1",
        ]
    );
    assert_eq!(screen.rows()[0].description, "Lamps does something.");
    screen.handle(Event::PickGame("1.20.1".to_owned()));
    screen.handle(found(page("", "1.20.1", 0), &[lamps()], 1));
    assert_eq!(
        about(&screen),
        ["by Someone, for Minecraft 1.20.1 with Fabric or Quilt"]
    );
}

#[test]
fn more_results_go_under_the_first_and_a_lost_page_can_be_asked_again() {
    let mut screen = open(&[]);
    screen.handle(Event::Type("a".to_owned()));
    screen.handle(Event::StoppedTyping);
    let one = |title: &str| hit(title, &[], &[]);
    screen.handle(found(page("a", "", 0), &[one("One"), one("Two")], 4));
    assert!(screen.has_more());
    let next = page("a", "", 2);
    let effect = Some(Effect::Search(next.clone()));
    // What is in the field by now is for the next search.
    screen.handle(Event::Type("ab".to_owned()));
    assert_eq!(screen.handle(Event::More), effect);
    assert_eq!(screen.handle(Event::More), None, "it is on its way");
    let answer = Event::Found {
        page: next.clone(),
        found: Err(lost()),
    };
    screen.handle(answer);
    assert_eq!(screen.lost(), Some(&lost()));
    assert_eq!(titles(&screen), ["One", "Two"]);
    assert_eq!(screen.handle(Event::Retry), effect);
    assert_eq!(screen.lost(), None);
    screen.handle(found(next, &[one("Two"), one("Three")], 4));
    assert_eq!(titles(&screen), ["One", "Two", "Three"]);
    assert!(screen.has_more());
}

#[test]
fn nothing_found_says_for_what() {
    let mut screen = open(&[]);
    assert_eq!(screen.in_their_place(), "Modrinth has no modpacks.");
    screen.handle(Event::Type("zxcv".to_owned()));
    screen.handle(Event::PickGame("1.20.1".to_owned()));
    screen.handle(found(page("zxcv", "1.20.1", 0), &[], 0));
    assert_eq!(
        screen.in_their_place(),
        "No modpacks match \"zxcv\" for Minecraft 1.20.1."
    );
}

#[test]
fn another_version_is_picked_from_a_list_that_is_asked_for_once() {
    let mut screen = open(&[lamps()]);
    let ask = |game: Option<&str>| {
        Some(Effect::ListVersions {
            project: "lamps".to_owned(),
            game: game.map(str::to_owned),
        })
    };
    assert_eq!(screen.handle(list_others()), ask(None));
    assert_eq!(screen.handle(list_others()), None);
    assert_eq!(screen.rows()[0].version, "Loading...");
    let versions = [
        version("2.0", VersionType::Release, &["1.21.1"]),
        version("3.0", VersionType::Beta, &["1.20.1", "26.4.1"]),
    ];
    let answer = |game: Option<&str>| Event::Versions {
        project: "lamps".to_owned(),
        game: game.map(str::to_owned),
        versions: Ok(versions.to_vec()),
    };
    screen.handle(answer(Some("1.20.1")));
    assert_eq!(screen.rows()[0].version, "Loading...", "not for this list");
    screen.handle(answer(None));
    let row = screen.rows().remove(0);
    let notes: Vec<&str> = row.versions.iter().map(|one| &*one.note).collect();
    assert_eq!(
        notes,
        ["newest, 1.21.1 with Fabric", "beta, 26.4.1 with Fabric"]
    );
    assert_eq!((&*row.version, row.chosen), ("2.0", 0));
    let pick = Event::PickVersion {
        project: "lamps".to_owned(),
        choice: "id of 3.0".to_owned(),
    };
    assert_eq!(screen.handle(pick), None);
    let row = screen.rows().remove(0);
    assert_eq!((&*row.version, row.chosen), ("3.0", 1));
    assert_eq!(row.about, "by Someone, for Minecraft 26.4.1 with Fabric");
    let effect = screen.handle(install("Lamps"));
    let picked = Some(Effect::Fetch {
        project: "lamps".to_owned(),
        version: Some(versions[1].clone()),
        game: None,
    });
    assert_eq!(effect, picked);

    // They were for any version of the game.
    screen.handle(Event::PickGame("1.20.1".to_owned()));
    screen.handle(found(page("", "1.20.1", 0), &[lamps()], 1));
    assert_eq!(screen.handle(list_others()), ask(Some("1.20.1")));
}

#[test]
fn one_pack_at_a_time_and_none_while_a_game_starts() {
    let mut screen = open(&[lamps(), hit("Lava", &[], &[])]);
    screen.set_game_starts(true);
    assert_eq!(screen.handle(install("Lamps")), None);
    assert_eq!(screen.handle(Event::OpenFile), None);
    screen.set_game_starts(false);
    let effect = screen.handle(install("Lamps"));
    assert!(matches!(effect, Some(Effect::Fetch { version: None, .. })));
    assert!(screen.is_busy());
    assert_eq!(screen.rows()[0].state, State::AtWork);
    assert_eq!(screen.rows()[0].about, "Getting the modpack");
    assert_eq!(screen.at_work(), None, "the row says it");
    assert_eq!(screen.handle(install("Lava")), None);
    assert_eq!(screen.handle(Event::OpenFile), None);

    // What comes of it after the cancel is no news.
    assert_eq!(screen.handle(Event::Cancel), Some(Effect::CancelJob));
    assert!(!screen.can_cancel());
    screen.handle(Event::Read(Err(lost())));
    assert_eq!((screen.problem(), screen.is_busy()), (None, false));

    screen.handle(install("Lava"));
    screen.handle(Event::Read(Err(lost())));
    assert_eq!(screen.problem(), Some(&lost()));
    let states: Vec<State> = screen.rows().iter().map(|row| row.state).collect();
    assert_eq!(states, [State::Offered, State::Failed]);
    screen.handle(install("Lamps"));
    assert_eq!(screen.problem(), None);
}

#[test]
fn a_file_picked_after_the_player_left_is_not_opened() {
    let mut screen = open(&[]);
    let file = || Event::Picked(Picked::File(PathBuf::from("folder/mine.mrpack")));
    assert_eq!(screen.handle(Event::OpenFile), Some(Effect::AskForFile));
    assert_eq!(screen.handle(Event::Back), None);
    assert_eq!(screen.handle(file()), None);
    screen.handle(Event::Open);
    assert_eq!(screen.handle(file()), None);

    screen.handle(Event::OpenFile);
    let read = Effect::ReadFile(PathBuf::from("folder/mine.mrpack"));
    assert_eq!(screen.handle(file()), Some(read));
    assert_eq!(
        screen.at_work().unwrap(),
        "Installing mine.mrpack. Getting the modpack."
    );
    screen.handle(Event::Read(Ok(None)));
    screen.handle(Event::OpenFile);
    screen.handle(Event::Picked(Picked::Nothing));
    assert!(screen.can_install());
    screen.handle(Event::OpenFile);
    screen.handle(Event::Picked(Picked::NotOpened));
    assert_eq!(screen.problem().unwrap().words, messages::NO_PACK_PICKER);
}
