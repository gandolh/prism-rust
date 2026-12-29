use prism_rust_core::installation::Entry;
use prism_rust_core::modplatform::modrinth::{PlannedMod, PresentMod};
use prism_rust_core::net::Url;
use prism_rust_core::net::download::Hash;
use prism_rust_core::task::Stage;

use super::*;
use crate::screens::installations::tests::entries;

fn installation(id: &str, version: &str) -> Installation {
    match entries(&[(id, "Survival", version)]).remove(0) {
        Entry::Ready(installation) => installation,
        unusable => panic!("{unusable:?}"),
    }
}

fn hit(title: &str, downloads: u64) -> Hit {
    Hit {
        project_id: title.to_lowercase(),
        title: title.to_owned(),
        description: format!("{title} does\n  something."),
        author: "Someone".to_owned(),
        downloads,
        ..Hit::default()
    }
}

fn page(text: &str, offset: u64) -> Page {
    let text = text.to_owned();
    Page { text, offset }
}

fn found(text: &str, offset: u64, titles: &[&str], total_hits: u64) -> Event {
    let hits = titles.iter().map(|title| hit(title, 1234)).collect();
    let found = Ok(SearchPage { hits, total_hits });
    let page = page(text, offset);
    Event::Found { page, found }
}

fn version(title: &str, number: &str, version_type: VersionType, day: u8) -> Version {
    Version {
        id: format!("{title} {number}"),
        project_id: title.to_lowercase(),
        version_number: number.to_owned(),
        version_type,
        date_published: format!("2026-01-0{day}"),
        ..Version::default()
    }
}

fn planned(title: &str, number: &str, version_type: VersionType, size: u64) -> PlannedMod {
    PlannedMod {
        title: title.to_owned(),
        version: version(title, number, version_type, 1),
        file_name: format!("{title}.jar"),
        size,
        url: Url::parse("https://example.org/mod.jar").unwrap(),
        sha512: Hash::from_hex(&"ab".repeat(64)).unwrap(),
    }
}

fn present(title: &str) -> PresentMod {
    PresentMod {
        title: title.to_owned(),
        file_name: format!("{title}.jar"),
    }
}

/// The view with an installation of its own.
struct Desk {
    screen: FindScreen,
    own: Installation,
    /// Whether no game starts.
    free: bool,
}

impl Desk {
    /// Open, with the most downloaded mods on it.
    fn open(titles: &[&str]) -> Self {
        let mut desk = Self {
            screen: FindScreen::default(),
            own: installation("1", "1.21.1 with Fabric 0.16.10"),
            free: true,
        };
        desk.say(Event::Open);
        desk.say(found("", 0, titles, titles.len() as u64));
        desk
    }

    fn say(&mut self, event: Event) -> Vec<Effect> {
        self.screen.handle(event, Some(&self.own), self.free)
    }

    fn states(&self) -> Vec<(String, State)> {
        let rows = self.screen.rows().into_iter();
        rows.map(|row| (row.about, row.state)).collect()
    }

    fn plan(&self, add: Vec<PlannedMod>) -> InstallPlan {
        InstallPlan {
            installation: self.own.clone(),
            title: add[0].title.clone(),
            add,
            already_there: Vec::new(),
            switch_on: Vec::new(),
        }
    }

    /// Up to the question.
    fn ask_for(&mut self, title: &str) -> InstallPlan {
        let project = title.to_lowercase();
        self.say(Event::Install(project.clone()));
        let api = planned("Fabric API", "0.116", VersionType::Release, 2_140_000);
        let own = planned(title, "0.6", VersionType::Release, 373_661);
        let plan = self.plan(vec![own, api]);
        self.say(Event::Planned {
            project,
            plan: Ok(plan.clone()),
        });
        plan
    }
}

const CREDITS: &str = "by Someone, 1,234 downloads";

#[test]
fn it_opens_with_the_most_downloaded_mods() {
    let mut desk = Desk::open(&[]);
    let own = desk.own.clone();
    let effects = desk.say(Event::Open);
    let asked = Effect::Search(own.clone(), page("", 0));
    assert_eq!(effects, [asked, Effect::LookUp(own)]);
    assert_eq!(
        desk.screen.heading(),
        "Mods for Minecraft 1.21.1 with Fabric"
    );
    assert_eq!(desk.screen.in_their_place(), "Searching Modrinth");
    desk.say(found("", 0, &["Sodium", "Lamps"], 2));
    assert_eq!(desk.screen.in_their_place(), "");
    let row = &desk.screen.rows()[0];
    assert_eq!((&*row.title, &*row.about), ("Sodium", CREDITS));
    assert_eq!(row.description, "Sodium does something.");
    assert_eq!(row.version, "Newest version");

    desk.own = installation("1", "1.21.1");
    assert_eq!(desk.say(Event::Open), []);
    let words = "Add a loader to this installation to use mods.";
    assert_eq!(desk.screen.in_their_place(), words);
    assert!(!desk.screen.can_search());
}

#[test]
fn a_text_is_searched_for_once_nothing_more_is_typed() {
    let mut desk = Desk::open(&["Sodium"]);
    let own = desk.own.clone();
    for text in ["l", "la", "lamps "] {
        let effects = desk.say(Event::Type(text.to_owned()));
        assert_eq!(effects, [Effect::WaitForMore]);
    }
    let asked = Effect::Search(own.clone(), page("lamps", 0));
    assert_eq!(desk.say(Event::StoppedTyping), [asked]);
    assert!(desk.screen.is_searching());
    // The old ones stay until then.
    let words = "Mods for Minecraft 1.21.1 with Fabric (searching)";
    assert_eq!(
        (&*desk.screen.heading(), desk.screen.rows().len()),
        (words, 1)
    );
    // Nothing new was typed.
    desk.say(Event::Type("lamps".to_owned()));
    assert_eq!(desk.say(Event::StoppedTyping), []);

    // An answer to an older question is not the one that is waited for.
    desk.say(found("la", 0, &["Lava"], 1));
    assert!(desk.screen.is_searching());
    desk.say(found("lamps", 0, &[], 0));
    assert_eq!(
        desk.screen.in_their_place(),
        "No mods match \"lamps\" for Minecraft 1.21.1 with Fabric."
    );

    let page = page("lamps", 0);
    let lost = Failure::plain(messages::NO_MODRINTH);
    desk.say(Event::Retry);
    let found = Err(lost.clone());
    desk.say(Event::Found { page, found });
    assert_eq!(desk.screen.lost(), Some(&lost));
    assert_eq!(desk.screen.in_their_place(), "");
    assert!(desk.screen.rows().is_empty());
    let again = desk.say(Event::Retry);
    assert!(matches!(&again[..], [Effect::Search(_, page)] if page.text == "lamps"));
    assert_eq!(desk.screen.lost(), None);
}

#[test]
fn more_results_go_under_the_others() {
    let mut desk = Desk::open(&["Sodium", "Lamps"]);
    assert!(!desk.screen.has_more());
    desk.say(found("", 0, &["Sodium", "Lamps"], 4));
    // It was asked for already.
    assert!(!desk.screen.has_more());

    desk.say(Event::Retry);
    desk.say(found("", 0, &["Sodium", "Lamps"], 4));
    assert!(desk.screen.has_more());
    // What is in the field by now isn't what the next page is of.
    desk.say(Event::Type("wires".to_owned()));
    let more = desk.say(Event::More);
    assert_eq!(more, [Effect::Search(desk.own.clone(), page("", 2))]);
    assert_eq!(desk.say(Event::More), [], "one at a time");
    desk.say(found("", 2, &["Lamps", "Maps"], 4));
    let titles: Vec<_> = desk
        .screen
        .rows()
        .into_iter()
        .map(|row| row.title)
        .collect();
    assert_eq!(titles, ["Sodium", "Lamps", "Maps"]);
    desk.say(Event::More);
    desk.say(found("", 3, &["Maps"], 4));
    assert!(!desk.screen.has_more(), "nothing new came");
}

#[test]
fn another_version_is_picked_on_the_row() {
    let mut desk = Desk::open(&["Sodium"]);
    let pick = |choice: &str| Event::PickVersion {
        project: "sodium".to_owned(),
        choice: choice.to_owned(),
    };
    let texts = |desk: &Desk| -> Vec<_> {
        let row = desk.screen.rows().remove(0);
        let choices = row.versions.into_iter();
        choices.map(|one| (one.text, one.note)).collect()
    };
    let words = |text: &str, note: &str| (text.to_owned(), note.to_owned());
    assert_eq!(
        texts(&desk),
        [words("Newest version", ""), words("Other versions", "")]
    );
    assert_eq!(desk.say(pick("")), []);
    let others = desk.screen.rows()[0].versions[1].id.clone();
    let listed = Effect::ListVersions(desk.own.clone(), "sodium".to_owned());
    assert_eq!(desk.say(pick(&others)), [listed]);
    assert_eq!(desk.screen.rows()[0].version, "Loading...");
    assert_eq!(desk.say(pick(&others)), [], "it is on its way");

    let versions = vec![
        version("Sodium", "0.7-beta", VersionType::Beta, 3),
        version("Sodium", "0.6", VersionType::Release, 2),
        version("Sodium", "0.5", VersionType::Release, 1),
    ];
    desk.say(Event::Versions {
        project: "sodium".to_owned(),
        versions: Ok(versions),
    });
    assert_eq!(
        texts(&desk),
        [
            words("0.7-beta", "beta"),
            words("0.6", "newest"),
            words("0.5", "")
        ]
    );
    assert_eq!(desk.screen.rows()[0].chosen, Some(1));
    desk.say(pick("Sodium 0.7-beta"));
    assert_eq!(desk.screen.rows()[0].version, "0.7-beta");
    let plan = desk.say(Event::Install("sodium".to_owned()));
    let expected = Effect::Plan {
        installation: desk.own.clone(),
        project: "sodium".to_owned(),
        version: Some("Sodium 0.7-beta".to_owned()),
    };
    assert_eq!(plan, [expected]);
}

#[test]
fn nothing_is_installed_before_the_yes() {
    let mut desk = Desk::open(&["Sodium", "Lamps"]);
    let own = desk.own.clone();
    let plan = desk.say(Event::Install("sodium".to_owned()));
    let newest = Effect::Plan {
        installation: own,
        project: "sodium".to_owned(),
        version: None,
    };
    assert_eq!(plan, [newest]);
    assert_eq!(desk.states()[0].0, "Looking up what it needs");
    assert!(!desk.screen.can_install() && !desk.screen.is_busy());
    assert_eq!(
        desk.say(Event::Install("lamps".to_owned())),
        [],
        "one at a time"
    );

    // The player gives up on it, and what is found out comes too late.
    desk.say(Event::Cancel);
    let late = desk.plan(vec![planned("Sodium", "0.6", VersionType::Release, 1)]);
    desk.say(Event::Planned {
        project: "sodium".to_owned(),
        plan: Ok(late),
    });
    assert_eq!(desk.screen.question(), None);

    desk.ask_for("Sodium");
    assert_eq!(
        desk.screen.question().unwrap(),
        "Install Sodium 0.6 and what it needs?\n\nSodium 0.6, 374 KB\nFabric API 0.116, 2.1 MB"
    );
    desk.say(Event::No);
    assert_eq!(desk.screen.question(), None);
    assert!(desk.screen.can_install());

    let plan = desk.ask_for("Sodium");
    desk.free = false;
    assert_eq!(desk.say(Event::Yes), [], "a game starts");
    desk.free = true;
    assert_eq!(desk.say(Event::Yes), [Effect::Run(plan)]);
    assert!(desk.screen.is_busy());
    let progress = Progress {
        stage: Stage::Downloading,
        files_done: 1,
        files_total: 3,
        ..Progress::default()
    };
    desk.say(Event::Progress(progress));
    let at_work = ("Downloading 2 of 3 mods".to_owned(), State::AtWork);
    assert_eq!(desk.states()[0], at_work);
}

#[test]
fn an_install_ends_as_installed_cancelled_or_failed() {
    let mut desk = Desk::open(&["Sodium", "Fabric API", "Lamps"]);
    let offered = (CREDITS.to_owned(), State::Offered);
    desk.ask_for("Sodium");
    desk.say(Event::Yes);
    assert_eq!(desk.say(Event::Cancel), [Effect::CancelInstall]);
    assert!(
        !desk.screen.can_cancel() && desk.screen.is_busy(),
        "it still ends"
    );
    desk.say(Event::Ended(Ok(None)));
    assert!(!desk.screen.is_busy());
    assert_eq!(
        desk.states(),
        [offered.clone(), offered.clone(), offered.clone()]
    );

    let failure = Failure::plain("Modrinth sent a damaged file for Lamps.");
    desk.ask_for("Lamps");
    desk.say(Event::Yes);
    desk.say(Event::Ended(Err(failure.clone())));
    assert_eq!(desk.screen.problem(), Some(&failure));
    let failed = ("Not installed".to_owned(), State::Failed);
    assert_eq!(desk.states()[2], failed);

    desk.ask_for("Sodium");
    assert_eq!(desk.screen.problem(), None);
    desk.say(Event::Yes);
    let kept = Kept {
        title: "Fabric API".to_owned(),
        files: vec!["own.jar".to_owned()],
    };
    let done = Installed {
        kept: vec![kept],
        ..Installed::default()
    };
    desk.say(Event::Ended(Ok(Some(done))));
    let installed = (CREDITS.to_owned(), State::Installed);
    assert_eq!(desk.states(), [installed.clone(), installed, failed]);
    assert_eq!(
        desk.screen.notes(),
        "Fabric API was already in the mods folder as own.jar, so it was kept."
    );
}

#[test]
fn an_install_goes_on_behind_another_view() {
    let mut desk = Desk::open(&["Sodium"]);
    desk.ask_for("Sodium");
    desk.say(Event::Yes);
    let back = desk.say(Event::Back);
    assert_eq!(back, [Effect::ReadFolder(desk.own.clone())]);
    assert!(!desk.screen.is_open() && desk.screen.is_busy());
    let words = "Installing Sodium. Getting ready.";
    assert_eq!(desk.screen.at_work().as_deref(), Some(words));

    // The same mod in another installation is another matter.
    desk.own = installation("2", "1.21.1 with Fabric 0.16.10");
    desk.say(Event::Open);
    desk.say(found("", 0, &["Sodium"], 1));
    assert_eq!(desk.states()[0].1, State::Offered);
    desk.say(Event::Ended(Ok(Some(Installed::default()))));
    assert_eq!(desk.states()[0].1, State::Offered);

    // A question goes with its view, and so does a plan that isn't made yet.
    desk.ask_for("Sodium");
    desk.say(Event::Back);
    assert_eq!(desk.screen.question(), None);
    assert!(desk.screen.can_install());
}

#[test]
fn what_is_in_the_folder_is_not_offered() {
    let mut desk = Desk::open(&["Sodium", "Lamps"]);
    let known = |installation: &str| Event::Known {
        installation: installation.to_owned(),
        projects: HashSet::from(["lamps".to_owned()]),
    };
    desk.say(known("2"));
    assert_eq!(desk.states()[1].1, State::Offered);
    desk.say(known("1"));
    assert_eq!(desk.states()[1].1, State::Installed);

    // It came there while the list was on the screen.
    desk.say(Event::Install("sodium".to_owned()));
    let mut plan = desk.plan(vec![planned("Sodium", "0.6", VersionType::Release, 1)]);
    plan.add.clear();
    plan.already_there.push(present("Sodium"));
    desk.say(Event::Planned {
        project: "sodium".to_owned(),
        plan: Ok(plan),
    });
    assert_eq!(desk.screen.question(), None);
    assert_eq!(desk.states()[0].1, State::Installed);
}

#[test]
fn a_question_names_everything_that_will_change() {
    let desk = Desk::open(&[]);
    let mut plan = desk.plan(vec![planned("Sodium", "0.6", VersionType::Beta, 1_449_000)]);
    let ask = messages::install_question;
    assert_eq!(ask(&plan), "Install Sodium 0.6 (beta)? It is 1.4 MB.");
    plan.already_there = vec![present("Fabric API"), present("Lamps")];
    assert_eq!(
        ask(&plan),
        "Install Sodium 0.6 (beta)? It is 1.4 MB.\n\nAlready installed: Fabric API, Lamps"
    );
    plan.switch_on = vec![present("Indium")];
    assert_eq!(
        ask(&plan),
        "Install Sodium 0.6 (beta) and what it needs?\n\nSodium 0.6 (beta), 1.4 MB\n\n\
         Already installed: Fabric API, Lamps\nWill be switched on: Indium"
    );
}
