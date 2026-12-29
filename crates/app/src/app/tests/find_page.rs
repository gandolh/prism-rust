//! The view that finds mods, with a stand-in for Modrinth that has a few made-up ones.

use serde_json::{Value, json};
use sha2::{Digest, Sha512};
use wiremock::matchers::{method, query_param};

use super::mods_page::{FABRIC, jar};
use super::*;
use crate::screens::mods::find::State;
use prism_rust_core::net::download::Hash;
use prism_rust_core::task::{Progress, Stage};

pub(super) const API: &str = "/api.modrinth.com/v2";
const LONG_NAME: &str = "A Mod Whose Author Couldn't Stop Naming It Until the Line Was Full and Then \
    Went On for a While";

fn slug(title: &str) -> String {
    title.to_lowercase().replace([' ', '\''], "-")
}

fn hit(title: &str, author: &str, downloads: u64, description: &str) -> Value {
    json!({
        "project_id": slug(title),
        "slug": slug(title),
        "title": title,
        "author": author,
        "downloads": downloads,
        "description": description,
    })
}

fn lamps() -> [Value; 4] {
    [
        hit(
            "Lamps",
            "Wick",
            1_234_567,
            "Lamps for every wall, and one for the pocket.",
        ),
        hit("Lamp Library", "Wick", 9_120_334, "What Wick's mods share."),
        hit(
            "Lava Lamps",
            "Ember",
            48_210,
            "They glow, they bubble, and they set fire to the carpet.",
        ),
        hit(
            "Lamp Posts",
            "Mason",
            1,
            "For roads that are long and dark.",
        ),
    ]
}

/// What a mod's file has in it.
fn file(title: &str, number: &str) -> Vec<u8> {
    jar("fabric.mod.json", title, number)
}

pub(super) fn version(title: &str, number: &str, kind: &str, day: u8, needs: &[&str]) -> Value {
    let bytes = file(title, number);
    let name = format!("{}-{number}.jar", slug(title));
    let sum: [u8; 64] = Sha512::digest(&bytes).into();
    let needs = needs.iter().map(|title| {
        json!({ "project_id": slug(title), "version_id": null, "dependency_type": "required" })
    });
    json!({
        "id": format!("{}-{number}", slug(title)),
        "project_id": slug(title),
        "version_number": number,
        "version_type": kind,
        "date_published": format!("2026-01-{day}T10:00:00Z"),
        "loaders": ["fabric"],
        "game_versions": ["1.21.1"],
        "dependencies": needs.collect::<Vec<_>>(),
        "files": [{
            "url": format!("https://cdn.modrinth.com/data/{name}"),
            "filename": name,
            "primary": true,
            "size": bytes.len(),
            "hashes": { "sha512": Hash::Sha512(sum).to_string() },
        }],
    })
}

impl Desk {
    pub(super) fn serve(&self, mock: wiremock::MockBuilder, answer: &Value) {
        let answer = ResponseTemplate::new(200).set_body_json(answer);
        self.runtime
            .block_on(mock.respond_with(answer).mount(&self.server));
    }

    fn serve_search(&self, text: &str, hits: &[Value], total: usize) {
        self.serve_page(text, 0, hits, total);
    }

    fn serve_page(&self, text: &str, offset: usize, hits: &[Value], total: usize) {
        let mock = Mock::given(path(format!("{API}/search")))
            .and(query_param("query", text))
            .and(query_param("offset", offset.to_string()));
        self.serve(mock, &json!({ "hits": hits, "total_hits": total }));
    }

    /// A project with its versions and their files.
    pub(super) fn serve_mod(&self, title: &str, versions: &[Value]) {
        let own = format!("{API}/project/{}", slug(title));
        let project = json!({
            "id": slug(title), "slug": slug(title), "title": title, "project_type": "mod"
        });
        self.serve(Mock::given(path(own.clone())), &project);
        self.serve(
            Mock::given(path(format!("{own}/version"))),
            &json!(versions),
        );
        for version in versions {
            let name = version["files"][0]["filename"].as_str().unwrap();
            let number = version["version_number"].as_str().unwrap();
            let bytes = ResponseTemplate::new(200).set_body_bytes(file(title, number));
            let mock = Mock::given(path(format!("/cdn.modrinth.com/data/{name}")));
            self.runtime
                .block_on(mock.respond_with(bytes).mount(&self.server));
        }
    }

    /// The page of Survival, which has a mod that Modrinth knows.
    fn with_modrinth(width: u32, height: u32) -> Self {
        let api = ("fabric-api.jar", "fabric.mod.json", "Fabric API", "0.116");
        let desk = Self::with_mods(width, height, &[api]);
        let known = version("Fabric API", "0.116", "release", 10, &[]);
        let sum = known["files"][0]["hashes"]["sha512"].as_str().unwrap();
        let found = json!({ sum: known });
        let mock = Mock::given(method("POST")).and(path(format!("{API}/version_files")));
        desk.serve(mock, &found);
        desk.serve_mod("Fabric API", &[known]);
        desk
    }

    fn open_find(&mut self) {
        self.do_click("Find mods");
        self.wait_until(|app| !app.mods.borrow().find().is_searching());
    }

    fn find<T>(&self, read: impl FnOnce(FindView<'_>) -> T) -> T {
        let window = self.app.window.borrow();
        read(window.as_ref().unwrap().global::<FindView>())
    }

    pub(super) fn type_in(&self, text: &str) {
        for letter in text.chars() {
            self.press(letter);
        }
    }

    /// Lets this much time go by.
    pub(super) fn wait(&self, time: Duration) {
        let clock = &self.screen.clock;
        clock.set(clock.get() + time);
        update_timers_and_animations();
    }

    fn search_for(&mut self, text: &str) {
        self.type_in(text);
        self.catch_up();
        self.wait(Duration::from_millis(300));
        self.receive();
        self.wait_until(|app| !app.mods.borrow().find().is_searching());
    }

    fn found(&self) -> Vec<(String, State)> {
        let rows = self.app.mods.borrow().find().rows().into_iter();
        rows.map(|row| (row.title, row.state)).collect()
    }

    pub(super) fn asked(&self, start: &str) -> usize {
        let all = self.runtime.block_on(self.server.received_requests());
        let all = all.unwrap().into_iter();
        all.filter(|one| one.url.path().starts_with(start)).count()
    }

    /// Clicks Install on the row at this place, of those that have the button.
    fn click_install(&mut self, place: usize) {
        let window = self.app.window.borrow();
        let window = window.as_ref().unwrap();
        let button = ElementHandle::find_by_accessible_label(window, "Install").nth(place);
        self.click_on(&button.unwrap());
    }
}

#[test]
fn a_mod_is_found_and_installed_with_what_it_needs() {
    let mut desk = Desk::with_modrinth(1280, 720);
    desk.serve_search("", &lamps()[1..2], 1);
    desk.serve_search("lamp", &lamps(), 4);
    let needs = ["Fabric API", "Lamp Library"];
    let lamps = [
        version("Lamps", "2.2-beta", "beta", 21, &[]),
        version("Lamps", "2.1.0", "release", 20, &needs),
    ];
    desk.serve_mod("Lamps", &lamps);
    let library = version("Lamp Library", "8.0.3", "release", 19, &["Fabric API"]);
    desk.serve_mod("Lamp Library", &[library]);

    desk.do_click("Find mods");
    desk.screen.picture("find-first");
    desk.wait_until(|app| !app.mods.borrow().find().is_searching());
    let heading = desk.find(|view| view.get_heading());
    assert_eq!(heading, "Mods for Minecraft 1.21.1 with Fabric");
    desk.screen.picture("find-popular");

    // The keyboard is in the field from the start. Nothing is asked for while the player types.
    let searches = format!("{API}/search");
    desk.type_in("lamp");
    desk.catch_up();
    desk.wait(Duration::from_millis(299));
    assert!(desk.messages.try_recv().is_err());
    desk.wait(Duration::from_millis(1));
    desk.receive();
    desk.screen.picture("find-searching");
    desk.wait_until(|app| !app.mods.borrow().find().is_searching());
    assert_eq!(desk.asked(&searches), 2);
    desk.screen.picture("find-results");

    desk.click_install(0);
    desk.catch_up();
    desk.wait_until(|app| app.mods.borrow().find().question().is_some());
    desk.screen.picture("find-question");
    let sizes = [file("Lamps", "2.1.0"), file("Lamp Library", "8.0.3")];
    assert!(sizes.iter().all(|bytes| bytes.len() < 1000));
    assert_eq!(
        desk.find(|view| view.get_question()),
        "Install Lamps 2.1.0 and what it needs?\n\nLamps 2.1.0, 1 KB\nLamp Library 8.0.3, 1 KB\n\n\
         Already installed: Fabric API"
    );
    assert_eq!(desk.asked("/cdn"), 0, "nothing before the yes");
    assert!(desk.view(|view| view.get_can_play()));
    desk.click_on(&desk.last_control("Install"));
    desk.catch_up();
    assert!(!desk.view(|view| view.get_can_play()), "it waits");
    desk.wait_until(|app| !app.mods.borrow().is_busy());
    assert!(desk.view(|view| view.get_can_play()));
    let files = [
        "fabric-api.jar",
        "lamp-library-8.0.3.jar",
        "lamps-2.1.0.jar",
    ];
    assert_eq!(desk.files(), files);
    let states: Vec<_> = desk.found().into_iter().map(|(_, state)| state).collect();
    let (there, offered) = (State::Installed, State::Offered);
    assert_eq!(states, [there, there, offered, offered]);
    desk.screen.picture("find-installed");

    desk.click("Back to your mods");
    desk.catch_up();
    desk.wait_until(|app| app.mods.borrow().can_change());
    desk.screen.picture("find-back");
    assert!(desk.has("Lamp Library") && !desk.has("Search Modrinth"));
}

#[test]
fn a_row_says_what_is_done_with_its_mod() {
    let mut desk = Desk::with_modrinth(1280, 720);
    let mut hits = lamps().to_vec();
    let words = "What most Fabric mods stand on.";
    hits.insert(0, hit("Fabric API", "modmuss50", 96_004_511, words));
    desk.serve_search("", &hits, 5);
    let lost = version("Lava Lamps", "1.0", "release", 20, &["Lamp Posts"]);
    desk.serve_mod("Lava Lamps", &[lost]);
    desk.serve_mod("Lamp Posts", &[]);
    let lamps = version("Lamps", "2.1.0", "release", 20, &[]);
    desk.serve_mod("Lamps", &[lamps]);
    desk.open_find();
    desk.wait_until(|app| app.mods.borrow().find().rows()[0].state == State::Installed);
    desk.screen.picture("find-rows");

    // The third row with the button, after Lamps and Lamp Library.
    desk.click_install(2);
    desk.catch_up();
    desk.wait_until(|app| app.mods.borrow().find().can_install());
    assert_eq!(
        desk.find(|view| view.get_problem()),
        "Lava Lamps needs Lamp Posts, which has no version for Minecraft 1.21.1 with Fabric."
    );
    assert_eq!(desk.found()[3].1, State::Failed);

    // What the worker sends stays unread, so the install goes on.
    desk.screen.picture("find-failed");
    desk.click_install(0);
    desk.catch_up();
    desk.wait_until(|app| app.mods.borrow().find().question().is_some());
    desk.app.receive(Message::FindMods(find::Event::Yes));
    let progress = Progress {
        stage: Stage::Downloading,
        files_done: 1,
        files_total: 3,
        ..Progress::default()
    };
    desk.app
        .receive(Message::FindMods(find::Event::Progress(progress)));
    desk.screen.picture("find-installing");
    let at_work = desk.app.mods.borrow().find().rows().remove(1);
    assert_eq!(at_work.about, "Downloading 2 of 3 mods");
    assert!(!desk.find(|view| view.get_can_install()));
    desk.app.receive(Message::FindMods(find::Event::Back));
    desk.screen.picture("find-installing-back");
    let words = desk.mods(|view| view.get_at_work());
    assert_eq!(words, "Installing Lamps. Downloading 2 of 3 mods.");
}

#[test]
fn without_a_result_a_network_or_a_loader_the_view_says_so() {
    let mut desk = Desk::with_modrinth(1280, 720);
    desk.serve_search("", &lamps(), 4);
    desk.serve_search("zxcv", &[], 0);
    desk.open_find();
    desk.search_for("zxcv");
    desk.screen.picture("find-nothing");
    assert_eq!(
        desk.find(|view| view.get_in_their_place()),
        "No mods match \"zxcv\" for Minecraft 1.21.1 with Fabric."
    );

    // As a worker says it, which would first try for a while.
    let lost = Error::new(ErrorKind::Offline, "no way to the server");
    let page = find::Page {
        text: "zxcv".to_owned(),
        offset: 0,
    };
    let found = Err(messages::modrinth_failure(&lost, Path::new("latest.log")));
    let event = find::Event::Found { page, found };
    desk.app.receive(Message::FindMods(find::Event::Retry));
    desk.app.receive(Message::FindMods(event));
    desk.screen.picture("find-offline");
    let words = "Can't reach Modrinth. Check your connection and try again.";
    assert_eq!(desk.find(|view| view.get_lost()), words);
    assert_eq!(desk.find(|view| view.get_rows().row_count()), 0);
    desk.do_click("Retry");
    assert_eq!(desk.find(|view| view.get_lost()), "");

    // Another installation on Play has mods of its own.
    let old = Event::Choose(FABRIC[0].0.to_owned());
    desk.app.receive(Message::Play(old));
    assert!(!desk.find(|view| view.get_shown()));
    desk.wait_until(|app| !app.mods.borrow().find().is_open());
    desk.do_click("Find mods");
    desk.screen.picture("find-no-loader");
    let words = "Add a loader to this installation to use mods.";
    assert_eq!(desk.find(|view| view.get_in_their_place()), words);
    assert!(!desk.has("Search Modrinth"));
}

#[test]
fn many_results_and_a_long_question_fit_the_smallest_window() {
    let mut desk = Desk::with_modrinth(960, 600);
    let words = "It does what its name says, and then a few things its name says nothing about, \
                 which is why this line goes on past the end of its row.";
    let mut hits = vec![hit(LONG_NAME, "Somebody_With_A_Name", 312, words)];
    let names: Vec<String> = (1..50).map(|number| format!("Lamp {number:02}")).collect();
    hits.extend(names.iter().map(|name| hit(name, "Wick", 5, words)));
    desk.serve_search("", &hits, 120);
    let needed: Vec<String> = (1..=30).map(|number| format!("Part {number:02}")).collect();
    let needs: Vec<&str> = needed.iter().map(String::as_str).collect();
    let number = "1.21.1-0.16.10-build.271+everything";
    let long = [
        version(LONG_NAME, number, "release", 20, &needs),
        version(LONG_NAME, "1.21.1-0.16.10-build.270", "beta", 19, &[]),
    ];
    desk.serve_mod(LONG_NAME, &long);
    for name in &needed {
        desk.serve_mod(name, &[version(name, "1.0", "release", 11, &[])]);
    }
    desk.open_find();
    desk.screen.picture("find-small");
    assert!(desk.rows().len() < 10, "{} of 50 rows", desk.rows().len());

    // Its versions are listed when they are asked for, and stay on the row.
    let picker = format!("Version of {LONG_NAME}");
    desk.do_click(&picker);
    desk.screen.picture("find-small-versions");
    desk.press(Key::DownArrow);
    desk.press(Key::Return);
    desk.catch_up();
    let listed = |app: &App| {
        app.mods.borrow().find().rows()[0].versions.len() == 2
            && app.mods.borrow().find().rows()[0].version == number
    };
    desk.wait_until(listed);
    desk.screen.picture("find-small-listed");
    desk.do_click(&picker);
    desk.screen.picture("find-small-other-versions");
    let choices = desk.rows();
    let picked = choices.iter().filter(|(_, is_chosen)| *is_chosen);
    let picked: Vec<_> = picked.map(|(name, _)| name.as_str()).collect();
    assert_eq!(picked, [number]);
    desk.press(Key::Escape);

    desk.click_install(0);
    desk.catch_up();
    desk.wait_until(|app| app.mods.borrow().find().question().is_some());
    desk.screen.picture("find-small-question");
    let yes = desk.last_control("Install");
    let end = yes.absolute_position().y + yes.size().height;
    assert!(end < 600.0, "{end}");
    desk.press(Key::Escape);
    desk.catch_up();
    assert!(!desk.find(|view| view.get_asks()));
    assert_eq!(desk.asked("/cdn"), 0);
    assert_eq!(desk.files(), ["fabric-api.jar"]);

    // The last row asks for the next ones.
    let last = hit("Last Lamp", "Wick", 5, words);
    desk.serve_page("", 50, &[last], 51);
    desk.app.receive(Message::FindMods(find::Event::More));
    desk.wait_until(|app| !app.mods.borrow().find().is_searching());
    assert_eq!(desk.found().last().unwrap().0, "Last Lamp");
    assert_eq!(desk.find(|view| view.get_rows().row_count()), 51);
}
