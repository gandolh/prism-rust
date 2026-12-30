//! Servers with a loader: the form's three tabs, a server's mods and who can join. The jars and the
//! modpack are made here, and Modrinth knows none of them.

use std::io::{Cursor, Write as _};

use prism_rust_core::server::mods::{LeftOut, Notes, SaidBy, Why};
use serde_json::json;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::*;
use crate::screens::servers::form::{Origin, Wanted as New};
use crate::screens::servers::{Change, Done, Event};

/// What [`Desk::with_server_mods`] puts on a server.
const THREE: [&str; 3] = ["api-2.1.0.jar", "silent.jar", "zoom-2.1.0.jar.disabled"];

fn zip(files: &[(&str, &str)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in files {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn fabric_mod(id: &str, name: &str, environment: &str) -> Vec<u8> {
    let about = json!({
        "schemaVersion": 1, "id": id, "name": name, "version": "2.1.0", "environment": environment,
    });
    zip(&[("fabric.mod.json", &about.to_string())])
}

impl Desk {
    /// With the installations, and the form for a new server open on the version list.
    fn with_new_server(width: u32, height: u32) -> Self {
        let mut desk = Self::ready_with(
            width,
            height,
            &[
                ("00000001", "Lamps and maps", "1.21.1 with Fabric 0.16.10"),
                ("00000002", "Factory", "1.16.5 with NeoForge 21.1.1"),
                ("00000003", "Plain", "1.21.1"),
            ],
        );
        desk.serve_loaders("1.21.1", (200, FABRIC_LIST), (200, QUILT_LIST));
        desk.serve_loaders("26.4.1", (200, FABRIC_LIST), (200, QUILT_LIST));
        desk.open_servers();
        desk.do_click("New server");
        desk.wait_until(|app| app.servers.borrow().new_form().unwrap().can_pick_version());
        desk
    }

    /// Its label has the same name, and comes first.
    fn open_picker(&mut self, label: &str) {
        self.click_on(&self.control_of(label, AccessibleRole::Combobox));
        self.catch_up();
    }

    /// Clicks a row of the open picker.
    fn pick_row(&mut self, row: &str) {
        let row = self.control_of(row, AccessibleRole::ListItem);
        row.invoke_accessible_default_action();
        self.press(Key::Escape);
        self.catch_up();
    }

    fn wait_for_the_loaders(&mut self) {
        self.wait_until(|app| {
            let screen = app.servers.borrow();
            let loader = &screen.new_form().unwrap().loader;
            let loads = |row: &crate::screens::Choice| row.note == messages::LOADING;
            !loader.kinds().iter().any(loads) && loader.version_text() != messages::LOADING_VERSIONS
        });
    }

    fn pack_file(&self) -> std::path::PathBuf {
        let file = |path: &str, server: &str| {
            json!({
                "path": path, "fileSize": 2_400_000, "env": {"client": "required", "server": server},
                "hashes": {"sha1": "", "sha512": "0".repeat(128)},
                "downloads": [format!("https://cdn.modrinth.com/data/{path}")],
            })
        };
        let index = json!({
            "formatVersion": 1, "game": "minecraft", "versionId": "1", "name": "Mountains",
            "files": [
                file("mods/api.jar", "required"),
                file("mods/shaders.jar", "unsupported"),
                file("mods/web-map.jar", "optional"),
                file("mods/voice-chat.jar", "optional"),
            ],
            "dependencies": {"minecraft": "1.21.1", "fabric-loader": "0.16.10"},
        });
        let file = self.app.paths.logs().join("mountains.mrpack");
        std::fs::write(&file, zip(&[("modrinth.index.json", &index.to_string())])).unwrap();
        file
    }

    /// As when this server was just made, with what became of the files it was to have.
    fn made(&mut self, id: &str, notes: Notes) {
        let screen = self.app.servers.borrow();
        let known = screen.rows().into_iter().find(|row| row.id == id);
        assert!(known.is_some(), "it is on the list");
        drop(screen);
        let new = New {
            server: prism_rust_core::server::NewServer {
                name: "Lamps and maps".to_owned(),
                minecraft: "1.21.1".to_owned(),
                loader: None,
                memory_mb: None,
                port: 25565,
                operator: None,
            },
            origin: Origin::Nothing,
            with_snapshots: false,
            accepts_eula: false,
        };
        let done = Done::Made(id.to_owned(), notes);
        self.tell(Event::Changed(Change::Create(new), Ok(done)));
    }

    /// With three mods in the folder of a Fabric server, one of them switched off.
    fn with_server_mods(width: u32, height: u32, id: &str) -> Self {
        let desk = Self::with_servers(width, height, &[(id, "Friends", "eula world fabric")]);
        let mods = desk.app.paths.servers().join(id).join("mods");
        std::fs::create_dir_all(&mods).unwrap();
        for (file, bytes) in [
            ("api-2.1.0.jar", fabric_mod("api", "Common API", "*")),
            ("silent.jar", zip(&[("A.class", "")])),
            (
                "zoom-2.1.0.jar.disabled",
                fabric_mod("zoom", "Zoom", "client"),
            ),
        ] {
            std::fs::write(mods.join(file), bytes).unwrap();
        }
        let nothing = Mock::given(path("/api.modrinth.com/v2/version_files"))
            .respond_with(ResponseTemplate::new(200).set_body_string("{}"));
        desk.runtime.block_on(nothing.mount(&desk.server));
        desk
    }

    fn server_mods<T>(&self, read: impl FnOnce(ServerModsView<'_>) -> T) -> T {
        let window = self.app.window.borrow();
        read(window.as_ref().unwrap().global::<ServerModsView>())
    }

    /// The files of the list, on or off.
    fn mods_listed(&self) -> Vec<(String, String, bool)> {
        let rows = self.server_mods(|view| view.get_rows());
        let mods = rows.iter().filter(|row| row.sentence.is_empty());
        mods.map(|row| (row.file.into(), row.about.into(), row.on))
            .collect()
    }

    /// Until the list has these files, in this order.
    fn wait_for_mods(&mut self, files: &[&str]) {
        self.wait_until(|app| {
            let lines = app.servers.borrow().mod_lines();
            let mods = lines.iter().filter(|line| line.sentence.is_empty());
            mods.map(|line| &*line.file).eq(files.iter().copied())
        });
    }
}

fn some_notes() -> Notes {
    let left_out = [
        ("shaders-1.8.jar", Why::ForPlayers(SaidBy::Modrinth)),
        ("minimap-0.4.jar", Why::ForPlayers(SaidBy::Mod)),
        ("wires-3.jar", Why::Misfit("Made for Forge".to_owned())),
    ];
    let left_out = left_out.map(|(file, why)| LeftOut {
        file: file.to_owned(),
        why,
    });
    Notes {
        left_out: left_out.into(),
        unsure: vec!["silent.jar".to_owned()],
    }
}

fn a_loader_is_picked_for_a_new_server(width: u32, height: u32, name: &str) {
    let mut desk = Desk::with_new_server(width, height);
    desk.tell(Event::PickVersion("1.21.1".to_owned()));
    // What was just made has its place once it is drawn.
    desk.open_picker("Loader");
    desk.wait_for_the_loaders();
    desk.screen.picture(&format!("{name}-loaders"));
    let names: Vec<_> = desk.rows().into_iter().map(|(name, _)| name).collect();
    assert_eq!(names, ["None", "Fabric", "Quilt", "Forge", "NeoForge"]);
    desk.pick_row("Fabric");
    desk.wait_for_the_loaders();
    desk.screen.picture(&format!("{name}-fabric"));
    let shown = desk.servers(|view| {
        let has_version = !view.get_loader_version_text().is_empty();
        (view.get_memory_text(), has_version, view.get_can_create())
    });
    assert_eq!(shown, ("4 GB (default)".into(), true, true));
}

#[test]
fn a_new_server_gets_a_loader() {
    a_loader_is_picked_for_a_new_server(1280, 720, "server-form");
}

#[test]
fn the_smallest_window_holds_a_new_servers_loader() {
    a_loader_is_picked_for_a_new_server(960, 600, "server-form-small");
}

fn the_other_two_tabs(width: u32, height: u32, name: &str) {
    let mut desk = Desk::with_new_server(width, height);
    desk.screen.picture(&format!("{name}-new"));
    desk.do_click("From an installation");
    desk.screen.picture(&format!("{name}-no-installation"));
    assert!(!desk.servers(|view| view.get_can_create()));
    desk.open_picker("Installation");
    desk.pick_row("Factory");
    desk.screen.picture(&format!("{name}-old-forge"));
    let problem = desk.servers(|view| view.get_installation_problem());
    let words = "This version of Prism Rust can't make NeoForge servers for Minecraft 1.16.5 yet.";
    assert_eq!(problem, words);
    desk.open_picker("Installation");
    desk.pick_row("Lamps and maps");
    desk.screen.picture(&format!("{name}-installation"));
    let shown = desk.servers(|view| (view.get_name(), view.get_can_create()));
    assert_eq!(shown, ("Lamps and maps".into(), true));

    desk.do_click("From a modpack file");
    desk.screen.picture(&format!("{name}-no-pack"));
    desk.answer.replace(Picked::File(desk.pack_file()));
    desk.do_click("Choose a file");
    desk.wait_until(|app| {
        let screen = app.servers.borrow();
        screen.new_form().unwrap().optional().len() == 2
    });
    desk.screen.picture(&format!("{name}-pack"));
    desk.do_click("web-map.jar, 2.4 MB");
    desk.screen.picture(&format!("{name}-pack"));
    let shown = desk.servers(|view| (view.get_name(), view.get_pack_text()));
    let plays = "Mountains: 1.21.1, Fabric 0.16.10";
    assert_eq!(shown, ("Mountains".into(), plays.into()));
    let optional = desk.servers(|view| view.get_optional());
    let ticked: Vec<bool> = optional.iter().map(|file| file.on).collect();
    assert_eq!(ticked, [true, false], "nobody ticked the second");
}

#[test]
fn a_new_server_is_made_of_an_installation_or_a_modpack() {
    the_other_two_tabs(1280, 720, "server-form");
}

#[test]
fn the_smallest_window_holds_the_other_two_tabs() {
    the_other_two_tabs(960, 600, "server-form-small");
}

fn a_loader_servers_pages(width: u32, height: u32, name: &str, id: &str) {
    let mut desk = Desk::with_server_mods(width, height, id);
    desk.manage();
    desk.screen.picture(&format!("{name}-page"));
    let note = "Version 1.21.1, Fabric 0.16.10, port 25565";
    assert_eq!(desk.page().note, note);
    let delete = desk.control("Delete");
    let right = delete.absolute_position().x + delete.size().width;
    assert!(right <= width as f32 - 32.0, "{right}");

    // Opened by the new server, on what isn't there.
    desk.made(id, some_notes());
    desk.wait_for_mods(&THREE);
    desk.screen.picture(&format!("{name}-mods"));
    let on_trial = "Can't tell if it runs on a server";
    let listed = [
        ("api-2.1.0.jar", "May run on a server", true),
        ("silent.jar", on_trial, true),
        ("zoom-2.1.0.jar.disabled", "Only for the game window", false),
    ];
    let listed = listed.map(|(file, about, on)| (file.to_owned(), about.to_owned(), on));
    assert_eq!(desk.mods_listed(), listed);
    let rows = desk.server_mods(|view| view.get_rows());
    let sentences: Vec<_> = rows.iter().map(|row| row.sentence).take(4).collect();
    let told = [
        "shaders-1.8.jar was left out. Only for the game window, says Modrinth.",
        "minimap-0.4.jar was left out. Only for the game window, says the mod.",
        "wires-3.jar was left out. Made for Forge.",
        "Prism Rust couldn't tell if silent.jar works on a server.",
    ];
    assert_eq!(sentences, told);
}

#[test]
fn a_loader_server_shows_its_loader_and_its_mods() {
    a_loader_servers_pages(1280, 720, "loader-server", "0000003a");
}

#[test]
fn the_smallest_window_holds_a_loader_server() {
    a_loader_servers_pages(960, 600, "loader-server-small", "0000003b");
}

#[test]
fn a_servers_mods_are_changed_in_its_folder() {
    let id = "0000003c";
    let mut desk = Desk::with_server_mods(1280, 720, id);
    desk.manage();
    // The first of this name is in the sidebar.
    desk.click_on(&desk.last_control("Mods"));
    desk.catch_up();
    desk.wait_for_mods(&THREE);
    desk.screen.picture("server-mods");
    let folder = desk.app.paths.servers().join(id).join("mods");
    desk.click_on(&desk.control_of("Common API", AccessibleRole::Switch));
    desk.wait_for_mods(&[
        "api-2.1.0.jar.disabled",
        "silent.jar",
        "zoom-2.1.0.jar.disabled",
    ]);
    assert!(folder.join("api-2.1.0.jar.disabled").is_file());

    desk.do_click("Remove Zoom");
    desk.screen.picture("server-mods-remove");
    let question = desk.servers(|view| view.get_question());
    let words = "Remove Zoom? The file zoom-2.1.0.jar.disabled is deleted.";
    assert_eq!(question, words);
    assert!(folder.join("zoom-2.1.0.jar.disabled").is_file(), "not yet");
    desk.do_click("Remove");
    desk.wait_for_mods(&["api-2.1.0.jar.disabled", "silent.jar"]);
    assert!(!folder.join("zoom-2.1.0.jar.disabled").exists());

    let new = desk.app.paths.logs().join("lamps.jar");
    std::fs::write(&new, fabric_mod("lamps", "Lamps", "server")).unwrap();
    desk.answer.replace(Picked::File(new));
    desk.do_click("Add from file");
    desk.wait_for_mods(&["api-2.1.0.jar.disabled", "lamps.jar", "silent.jar"]);
    assert!(folder.join("lamps.jar").is_file());

    desk.tell(Event::State(id.to_owned(), State::Running));
    desk.screen.picture("server-mods-running");
    let locked = desk.server_mods(|view| view.get_locked());
    assert_eq!(locked, "Stop the server before changing its mods.");
    let switch = desk.control_of("Lamps", AccessibleRole::Switch);
    assert_eq!(switch.accessible_enabled(), Some(false));
}

fn nobody_can_join(width: u32, height: u32, name: &str, id: &str) {
    let mut desk = Desk::with_servers(width, height, &[(id, "Friends", "eula open fabric")]);
    desk.manage();
    desk.tell(Event::State(id.to_owned(), State::Running));
    desk.do_click("Join");
    desk.wait_until(|app| app.servers.borrow().problem().is_some());
    desk.screen.picture(name);
    let words = "Join needs an installation with Fabric 0.16.10 for Minecraft 1.21.1. The one this \
                 server came from works.";
    assert_eq!(desk.servers(|view| view.get_problem()), words);
    assert!(!desk.servers(|view| view.get_asks()));
}

#[test]
fn a_join_without_the_servers_loader_says_what_it_needs() {
    nobody_can_join(1280, 720, "loader-server-join", "0000003d");
}

#[test]
fn the_smallest_window_holds_what_a_join_needs() {
    nobody_can_join(960, 600, "loader-server-small-join", "0000003e");
}
