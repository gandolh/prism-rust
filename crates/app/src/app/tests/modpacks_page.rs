//! The view that adds a modpack, with a stand-in for Modrinth that has a few made-up ones.

use std::io::{Cursor, Write as _};

use prism_rust_core::net::download::Hash;
use prism_rust_core::task::{Progress, Stage};
use serde_json::{Value, json};
use sha2::{Digest, Sha512};
use wiremock::matchers::query_param;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::find_page::API;
use super::*;
use crate::screens::modpacks::State;

const CDN: &str = "/cdn.modrinth.com/data";
const LONG_NAME: &str = "A Modpack Whose Author Couldn't Stop Naming It Until the Line Was Full and \
    Then Went On for a While";

fn hit(id: &str, title: &str, author: &str, description: &str) -> Value {
    json!({
        "project_id": id, "slug": id, "title": title, "author": author,
        "downloads": 1000, "description": description,
        "versions": ["1.20.1", "1.21.1"], "categories": ["adventure", "fabric"],
    })
}

fn lamps() -> [Value; 3] {
    [
        hit(
            "lamps",
            "Lamps and more",
            "Wick",
            "A small pack about light, with a map to put it in.",
        ),
        hit(
            "lava",
            "Lava Days",
            "Ember",
            "The floor is lava, and so are the walls.",
        ),
        hit(
            "roads",
            "Long Roads",
            "Mason",
            "Walk, ride, build a bridge.",
        ),
    ]
}

fn sha512(bytes: &[u8]) -> String {
    Hash::Sha512(Sha512::digest(bytes).into()).to_string()
}

/// A file that the pack names, with its own name for its text.
fn file(client: &str, path: &str, base: &str) -> Value {
    let name = path.rsplit('/').next().unwrap();
    json!({
        "path": path,
        "env": { "client": client, "server": "optional" },
        "hashes": { "sha512": sha512(name.as_bytes()) },
        "downloads": [format!("{base}/{name}")],
        "fileSize": name.len(),
    })
}

fn pack_for(name: &str, dependencies: &Value, files: &[Value]) -> Vec<u8> {
    let index = json!({
        "formatVersion": 1, "game": "minecraft", "versionId": "1", "name": name,
        "files": files, "dependencies": dependencies,
    });
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in [
        ("modrinth.index.json", index.to_string()),
        ("overrides/config/lamps.txt", "on".to_owned()),
    ] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn pack(name: &str, files: &[Value]) -> Vec<u8> {
    let dependencies = json!({ "minecraft": "1.21.1", "fabric-loader": "0.16.10" });
    pack_for(name, &dependencies, files)
}

const USUAL: &str = "https://cdn.modrinth.com/data";

impl Desk {
    fn with_packs(width: u32, height: u32) -> Self {
        let desk = Self::ready_with(width, height, &TWO);
        desk.click("Installations");
        desk
    }

    fn serve_packs(&self, text: &str, hits: &[Value], total: usize) {
        let mock = Mock::given(path(format!("{API}/search"))).and(query_param("query", text));
        self.serve(mock, &json!({ "hits": hits, "total_hits": total }));
    }

    fn serve_bytes(&self, name: &str, answer: ResponseTemplate) {
        let mock = Mock::given(path(format!("{CDN}/{name}"))).respond_with(answer);
        self.runtime.block_on(mock.mount(&self.server));
    }

    /// The mods of a pack, each with its own name for its text.
    fn serve_files(&self, names: &[&str]) {
        for name in names {
            let answer = ResponseTemplate::new(200).set_body_string(*name);
            self.serve_bytes(name, answer);
        }
    }

    /// Two versions of a project: this pack, and a beta of it.
    fn serve_pack(&self, id: &str, pack: &[u8]) {
        let one = |number: &str, kind: &str, day: u8| {
            json!({
                "id": format!("{id}-{number}"), "project_id": id,
                "version_number": number, "version_type": kind,
                "date_published": format!("2026-01-{day}T10:00:00Z"),
                "loaders": ["fabric"], "game_versions": ["1.21.1"],
                "files": [{
                    "url": format!("{USUAL}/{id}.mrpack"), "filename": format!("{id}: 1.mrpack"),
                    "primary": true, "size": pack.len(), "hashes": { "sha512": sha512(pack) },
                }],
            })
        };
        let versions = json!([one("2.0-beta", "beta", 21), one("1.4.2", "release", 20)]);
        let mock = Mock::given(path(format!("{API}/project/{id}/version")));
        self.serve(mock, &versions);
        let answer = ResponseTemplate::new(200).set_body_bytes(pack);
        self.serve_bytes(&format!("{id}.mrpack"), answer);
    }

    fn open_packs(&mut self) {
        self.do_click("Add a modpack");
        self.wait_until(|app| !app.modpacks.borrow().is_searching());
    }

    fn packs<T>(&self, read: impl FnOnce(ModpacksView<'_>) -> T) -> T {
        let window = self.app.window.borrow();
        read(window.as_ref().unwrap().global::<ModpacksView>())
    }

    fn say(&self, event: modpacks::Event) {
        self.app.receive(Message::Modpacks(event));
    }

    fn install_first(&mut self) {
        self.click_on(&self.control("Install"));
        self.catch_up();
    }

    fn open_file(&mut self, name: &str, bytes: &[u8]) {
        let file = self.app.paths.root.join(name);
        std::fs::write(&file, bytes).unwrap();
        *self.answer.borrow_mut() = Picked::File(file);
        self.do_click("Open a modpack file");
    }

    fn wait_for_the_end(&mut self) {
        self.wait_until(|app| app.modpacks.borrow().can_install());
    }

    fn installed(&self) -> Vec<Installation> {
        let store = InstallationStore::new(&self.app.paths);
        let entries = self.runtime.block_on(store.list()).unwrap().into_iter();
        let ready = entries.filter_map(|entry| match entry {
            Entry::Ready(installation) => Some(installation),
            _ => None,
        });
        ready.collect()
    }

    /// Everything in the folder of the installations, hidden or not.
    fn folders(&self) -> usize {
        let all = std::fs::read_dir(self.app.paths.installations());
        all.unwrap().count()
    }
}

#[test]
fn a_modpack_is_found_and_becomes_an_installation() {
    let mut desk = Desk::with_packs(1280, 720);
    desk.screen.picture("packs-list");
    desk.serve_packs("", &lamps()[1..], 2);
    desk.serve_packs("lamp", &lamps(), 40);
    let bytes = pack(
        "Lamps and more",
        &[
            file("required", "mods/lamps.jar", USUAL),
            file("optional", "mods/minimap.jar", USUAL),
            file("optional", "mods/zoom.jar", USUAL),
        ],
    );
    desk.serve_pack("lamps", &bytes);
    desk.serve_files(&["lamps.jar", "minimap.jar", "zoom.jar"]);

    desk.do_click("Add a modpack");
    desk.screen.picture("packs-first");
    desk.wait_until(|app| !app.modpacks.borrow().is_searching());
    desk.screen.picture("packs-popular");
    // The keyboard is in the field from the start.
    desk.type_in("lamp");
    desk.catch_up();
    desk.wait(Duration::from_millis(299));
    assert!(desk.messages.try_recv().is_err());
    desk.wait(Duration::from_millis(1));
    desk.receive();
    desk.wait_until(|app| !app.modpacks.borrow().is_searching());
    desk.screen.picture("packs-results");
    assert!(desk.has("More results"));

    desk.click("Version of Lamps and more");
    desk.press(Key::DownArrow);
    desk.press(Key::Return);
    desk.catch_up();
    desk.wait_until(|app| app.modpacks.borrow().rows()[0].version == "1.4.2");
    desk.click("Version of Lamps and more");
    desk.screen.picture("packs-versions");
    desk.press(Key::Escape);

    desk.install_first();
    desk.wait_until(|app| app.modpacks.borrow().optional().is_some());
    desk.screen.picture("packs-optional");
    let files = desk.packs(|view| view.get_optional());
    let files: Vec<_> = files.iter().map(|file| (file.text, file.on)).collect();
    let (map, zoom) = ("minimap.jar, 1 KB".into(), "zoom.jar, 1 KB".into());
    assert_eq!(files, [(map, false), (zoom, false)]);
    assert_eq!(desk.asked(&format!("{CDN}/minimap")), 0);
    desk.do_click("zoom.jar, 1 KB");
    desk.screen.picture("packs-optional-on");
    desk.click_on(&desk.last_control("Install"));
    desk.catch_up();
    assert!(!desk.view(|view| view.get_can_play()), "it waits");
    desk.wait_for_the_end();
    desk.screen.picture("packs-installed");
    assert!(desk.view(|view| view.get_can_play()));

    let all = desk.installed();
    let made = all.iter().find(|one| one.name == "Lamps and more").unwrap();
    assert_eq!(made.minecraft(), "1.21.1");
    let game = InstallationStore::new(&desk.app.paths).game_folder(&made.id);
    let there = ["mods/lamps.jar", "mods/minimap.jar", "mods/zoom.jar"];
    let there = there.map(|path| game.join(path).exists());
    assert_eq!(there, [true, false, true]);
    assert!(game.join("config/lamps.txt").exists());
    assert_eq!(desk.view(|view| view.get_picker_text()), "Lamps and more");
    assert_eq!(
        desk.packs(|view| view.get_note()),
        "Lamps and more is installed. Press Play to start it."
    );
    desk.do_click("Back to installations");
    desk.screen.picture("packs-back");
    assert!(desk.has("Lamps and more") && !desk.has("Search Modrinth"));
}

#[test]
fn the_filter_is_one_version_of_the_game() {
    let mut desk = Desk::with_packs(1280, 720);
    let of_one = |games: &str| {
        let facets = format!(r#"[["project_type:modpack"],["versions:{games}"]]"#);
        Mock::given(path(format!("{API}/search"))).and(query_param("facets", facets))
    };
    let answer = json!({ "hits": lamps()[..1], "total_hits": 1 });
    desk.serve(of_one("1.20.1"), &answer);
    desk.serve_packs("", &lamps()[1..], 2);
    desk.open_packs();
    desk.do_click("Minecraft version");
    desk.screen.picture("packs-games");
    let games = desk.packs(|view| view.get_games());
    assert_eq!(games.row_data(0).unwrap().text, "Any version");
    let all: Vec<_> = games.iter().map(|game| game.text).collect();
    assert!(all.contains(&"1.20.1".into()) && !all.contains(&"1.6.4".into()));
    desk.say(modpacks::Event::PickGame("1.20.1".to_owned()));
    desk.press(Key::Escape);
    desk.wait_until(|app| !app.modpacks.borrow().is_searching());
    let row = desk.app.modpacks.borrow().rows().remove(0);
    assert_eq!(row.about, "by Wick, for Minecraft 1.20.1 with Fabric");
    assert_eq!(desk.packs(|view| view.get_game_text()), "1.20.1");
}

#[test]
fn a_file_from_the_disk_asks_about_other_hosts_first() {
    let mut desk = Desk::with_packs(1280, 720);
    desk.serve_packs("", &lamps(), 3);
    let base = desk.server.uri();
    let bytes = pack("Far lamps", &[file("required", "mods/far.jar", &base)]);
    let far = Mock::given(path("/far.jar"));
    let far = far.respond_with(ResponseTemplate::new(200).set_body_string("far.jar"));
    desk.runtime.block_on(far.mount(&desk.server));
    desk.open_packs();

    let question = "This modpack wants to download files from 127.0.0.1, which aren't Modrinth's usual \
        places. Download them anyway?";
    desk.open_file("far.mrpack", &bytes);
    desk.wait_until(|app| app.modpacks.borrow().question().is_some());
    desk.screen.picture("packs-hosts");
    assert_eq!(desk.packs(|view| view.get_question()), question);
    // Cancel has the keyboard.
    desk.press(Key::Return);
    desk.catch_up();
    assert!(desk.app.modpacks.borrow().can_install());
    assert_eq!((desk.asked("/far.jar"), desk.folders()), (0, 2));

    desk.open_file("far.mrpack", &bytes);
    desk.wait_until(|app| app.modpacks.borrow().question().is_some());
    desk.do_click("Download");
    desk.wait_for_the_end();
    assert_eq!((desk.asked("/far.jar"), desk.folders()), (1, 3));
    assert_eq!(desk.view(|view| view.get_picker_text()), "Far lamps");
}

#[test]
fn a_file_that_cant_be_installed_says_why() {
    let mut desk = Desk::with_packs(1280, 720);
    desk.serve_packs("", &lamps(), 3);
    desk.open_packs();
    // NeoForge began with 1.20.1.
    let old = json!({ "minecraft": "1.20", "neoforge": "47.1.106" });
    let bad = pack("Bad", &[file("required", "../../x", USUAL)]);
    for (bytes, words) in [
        (
            b"nothing".to_vec(),
            "This file isn't a Modrinth modpack Prism Rust can read.",
        ),
        (
            bad,
            "This modpack tries to write outside its folder (../../x). Nothing was installed.",
        ),
        (
            pack_for("Old", &old, &[]),
            "This modpack needs NeoForge for Minecraft 1.20, which this version of Prism Rust can't \
             install yet.",
        ),
    ] {
        desk.open_file("mine.mrpack", &bytes);
        desk.wait_for_the_end();
        assert_eq!(desk.packs(|view| view.get_problem()), words);
    }
    desk.screen.picture("packs-refused");
    assert_eq!((desk.asked("/cdn"), desk.folders()), (0, 2));
}

#[test]
fn an_install_goes_on_behind_the_list_until_it_is_cancelled() {
    let mut desk = Desk::with_packs(1280, 720);
    desk.serve_packs("", &lamps(), 3);
    let files = ["a.jar", "b.jar"].map(|name| file("required", &format!("mods/{name}"), USUAL));
    desk.serve_pack("lamps", &pack("Lamps and more", &files));
    desk.serve_files(&["a.jar"]);
    let late = ResponseTemplate::new(200).set_body_string("b.jar");
    desk.serve_bytes("b.jar", late.set_delay(Duration::from_secs(600)));
    desk.open_packs();
    desk.install_first();
    let words = "Downloading mods (2 of 2)";
    desk.wait_until(|app| app.modpacks.borrow().rows()[0].about == words);
    desk.screen.picture("packs-installing");
    assert_eq!(desk.app.modpacks.borrow().rows()[0].state, State::AtWork);
    assert_eq!(desk.folders(), 3);

    desk.do_click("Back to installations");
    desk.screen.picture("packs-installing-back");
    assert_eq!(
        desk.packs(|view| view.get_at_work()),
        "Installing Lamps and more. Downloading mods (2 of 2)."
    );
    assert!(!desk.view(|view| view.get_can_play()));
    let copying = Progress {
        stage: Stage::Preparing,
        files_total: 7,
        ..Progress::default()
    };
    desk.say(modpacks::Event::Progress(copying));
    assert_eq!(
        desk.packs(|view| view.get_at_work()),
        "Installing Lamps and more. Copying the modpack's files."
    );

    desk.do_click("Cancel");
    desk.wait_for_the_end();
    assert_eq!((desk.installed().len(), desk.folders()), (2, 2));
    assert_eq!(desk.packs(|view| view.get_problem()), "");
    assert!(desk.view(|view| view.get_can_play()));
}

#[test]
fn a_damaged_pack_and_no_network_are_told() {
    let mut desk = Desk::with_packs(1280, 720);
    desk.serve_packs("", &lamps(), 3);
    desk.serve_packs("zxcv", &[], 0);
    let files = [file("required", "mods/lamps.jar", USUAL)];
    desk.serve_pack("lamps", &pack("Lamps and more", &files));
    let other = ResponseTemplate::new(200).set_body_string("LAMPS.jar");
    desk.serve_bytes("lamps.jar", other);
    desk.open_packs();
    desk.install_first();
    desk.wait_for_the_end();
    desk.screen.picture("packs-damaged");
    assert_eq!(
        desk.packs(|view| view.get_problem()),
        "A file in this modpack didn't match its checksum (mods/lamps.jar). Nothing was installed. Try \
         again."
    );
    assert_eq!(desk.app.modpacks.borrow().rows()[0].state, State::Failed);
    assert_eq!(desk.folders(), 2);

    desk.type_in("zxcv");
    desk.catch_up();
    desk.wait(Duration::from_millis(300));
    desk.receive();
    desk.wait_until(|app| !app.modpacks.borrow().is_searching());
    desk.screen.picture("packs-nothing");
    assert!(desk.has("Retry") || desk.has("No modpacks match \"zxcv\"."));

    // As a worker says it, which would first try for a while.
    let lost = Error::new(ErrorKind::Offline, "no way to the server");
    let page = modpacks::Page {
        text: "zxcv".to_owned(),
        ..modpacks::Page::default()
    };
    desk.say(modpacks::Event::Retry);
    let found = Err(messages::modrinth_failure(&lost, Path::new("latest.log")));
    desk.say(modpacks::Event::Found { page, found });
    desk.screen.picture("packs-offline");
    assert!(desk.has("Retry"));
}

#[test]
fn a_start_deletes_what_a_cut_off_install_left() {
    let desk = Desk::sized(1280, 720);
    write_installations(&desk.app.paths, &TWO);
    let left = desk.app.paths.installations().join(".pack-a1b2c3");
    std::fs::create_dir_all(left.join("game")).unwrap();
    desk.app.start().unwrap();
    let start = Instant::now();
    while left.exists() {
        assert!(start.elapsed() < LONG, "it is still there");
        sleep(Duration::from_millis(2));
    }
    assert_eq!(desk.folders(), 2);
}

#[test]
fn long_names_fit_the_smallest_window() {
    let mut desk = Desk::with_packs(960, 600);
    desk.screen.picture("small-packs-list");
    let mut hits = lamps().to_vec();
    let author = "SomebodyWithAVeryLongAccountNameIndeed";
    let words = LONG_NAME.repeat(3);
    hits.insert(0, hit("long", LONG_NAME, author, &words));
    desk.serve_packs("", &hits, 40);
    let base = desk.server.uri();
    let mut files: Vec<Value> = (0..14)
        .map(|number| {
            let path = format!("mods/a-mod-with-quite-a-long-file-name-{number}+1.21.1.jar");
            file("optional", &path, USUAL)
        })
        .collect();
    files.push(file("optional", &format!("mods/{LONG_NAME}.jar"), USUAL));
    files.push(file("required", "mods/far.jar", &base));
    desk.serve_pack("long", &pack(LONG_NAME, &files));
    desk.open_packs();
    desk.screen.picture("small-packs-popular");
    desk.click(&format!("Version of {LONG_NAME}"));
    desk.press(Key::DownArrow);
    desk.press(Key::Return);
    desk.catch_up();
    desk.wait_until(|app| app.modpacks.borrow().rows()[0].version == "1.4.2");
    desk.click(&format!("Version of {LONG_NAME}"));
    desk.screen.picture("small-packs-versions");
    desk.press(Key::Escape);
    desk.install_first();
    desk.wait_until(|app| app.modpacks.borrow().optional().is_some());
    desk.screen.picture("small-packs-optional");
    desk.click_on(&desk.last_control("Install"));
    desk.catch_up();
    desk.wait_until(|app| app.modpacks.borrow().question().is_some());
    desk.screen.picture("small-packs-hosts");
    desk.press(Key::Escape);
    desk.catch_up();
    assert!(desk.app.modpacks.borrow().can_install());

    let long = format!("mods/{}.jar", LONG_NAME.replace(' ', "-"));
    let bad = pack(LONG_NAME, &[file("required", &format!("../{long}"), USUAL)]);
    desk.open_file("bad.mrpack", &bad);
    desk.wait_for_the_end();
    desk.screen.picture("small-packs-refused");
    desk.do_click("Back to installations");
    desk.screen.picture("small-packs-back");
    assert!(!desk.has("Search Modrinth"));
}
