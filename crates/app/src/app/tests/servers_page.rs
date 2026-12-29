//! The Servers page. Where a test starts a server or a game, a script stands for Java, and nothing of
//! Mojang's is there.

use super::ui::ServerRow;
use super::*;
use crate::screens::servers::tests::write;
use crate::screens::servers::{NotStarted, ServersScreen, System};
use prism_rust_core::server::{EULA_LINK, ServerStore, State};

const HOME: &str = "0000000a";

impl Desk {
    fn servers<T>(&self, read: impl FnOnce(ServersView<'_>) -> T) -> T {
        let window = self.app.window.borrow();
        read(window.as_ref().unwrap().global::<ServersView>())
    }

    /// With these servers, and the page open on their list.
    fn with_servers(width: u32, height: u32, servers: &[(&str, &str, &str)]) -> Self {
        let mut desk = Self::ready_with(width, height, &TWO);
        for (id, name, more) in servers {
            write(&desk.app.paths, id, name, "1.21.1", more);
        }
        desk.open_servers();
        desk
    }

    fn open_servers(&mut self) {
        self.do_click("Play");
        self.click("Servers");
        // The page is made when it is drawn.
        self.screen.picture("servers-opening");
        let addresses =
            |message: &Message| matches!(message, Message::Servers(servers::Event::Addresses(_)));
        let mut seen = 0;
        while seen < 2 {
            let message = self.receive();
            let listed = matches!(message, Message::Servers(servers::Event::Listed(_)));
            seen += usize::from(listed || addresses(&message));
        }
        // Not this computer's own.
        self.tell(servers::Event::Addresses(vec![
            "192.168.1.20".parse().unwrap(),
        ]));
    }

    fn tell(&self, event: servers::Event) {
        self.app.receive(Message::Servers(event));
    }

    /// Opens the page of the first server, with an address that isn't this computer's own.
    fn manage(&mut self) {
        self.click("Manage");
        self.wait_for_addresses();
    }

    /// The page asked for them.
    fn wait_for_addresses(&mut self) {
        while !matches!(
            self.receive(),
            Message::Servers(servers::Event::Addresses(_))
        ) {}
        self.tell(servers::Event::Addresses(vec![
            "192.168.1.20".parse().unwrap(),
        ]));
    }

    fn server_rows(&self) -> Vec<ServerRow> {
        self.servers(|view| view.get_rows()).iter().collect()
    }

    fn page(&self) -> ServerRow {
        self.servers(|view| view.get_server())
    }

    /// Gives the app what comes until the server on the page is this.
    fn wait_for(&mut self, status: &str) {
        self.wait_until(|app| {
            let window = app.window.borrow();
            let view = window.as_ref().unwrap().global::<ServersView>();
            view.get_server().status == status
        });
    }

    /// One change of a server and the new list.
    fn finish_the_servers_change(&mut self) {
        while !matches!(
            self.receive(),
            Message::Servers(servers::Event::Changed(..))
        ) {}
    }

    fn printed(&self) -> Vec<String> {
        let lines = self.servers(|view| view.get_console());
        lines.iter().map(Into::into).collect()
    }
}

/// How each of these is drawn on the list.
const FOUR: [(&str, &str, &str); 4] = [
    ("0000000a", "Friends", "eula world"),
    ("0000000b", "Skyblock", "eula world"),
    ("0000000c", "Survival", "eula world"),
    (
        "0000000d",
        "The long evening with everybody from the old school",
        "eula world",
    ),
];

#[test]
fn the_list_says_what_each_server_is_doing() {
    let mut desk = Desk::with_servers(1280, 720, &[]);
    let empty = desk.servers(|view| view.get_in_their_place());
    assert!(empty.starts_with("No servers yet."), "{empty}");
    desk.screen.picture("servers-empty");

    for (id, name, more) in FOUR {
        write(&desk.app.paths, id, name, "1.21.1", more);
    }
    let damaged = desk.app.paths.servers().join("0000000e");
    std::fs::create_dir_all(&damaged).unwrap();
    std::fs::write(damaged.join("server.toml"), "name =").unwrap();
    desk.open_servers();
    for (id, state) in [("0000000b", State::Starting), ("0000000c", State::Running)] {
        desk.tell(servers::Event::State(id.to_owned(), state));
    }
    desk.tell(servers::Event::State(
        "0000000d".to_owned(),
        State::Stopping,
    ));
    desk.screen.picture("servers-list");
    let rows = desk.server_rows();
    let shown = rows
        .iter()
        .map(|row| (&*row.id, &*row.status, row.can_join));
    let expected = [
        ("0000000a", "Stopped", false),
        ("0000000b", "Starting", false),
        ("0000000c", "Running", true),
        ("0000000d", "Stopping", false),
        ("0000000e", "", false),
    ];
    assert_eq!(shown.collect::<Vec<_>>(), expected);
}

#[test]
fn what_is_asked_and_told_is_drawn_over_the_page() {
    let mut desk = Desk::with_servers(1280, 720, &[(HOME, "Friends", "eula")]);
    desk.manage();
    desk.screen.picture("servers-page");
    let address = desk.servers(|view| view.get_address());
    assert_eq!(address, "Friends on your network join with 192.168.1.20.");
    let two = ["192.168.1.20", "10.0.0.7"].map(|one| one.parse().unwrap());
    desk.tell(servers::Event::Addresses(two.into()));
    desk.screen.picture("servers-two-addresses");

    desk.do_click("Delete");
    desk.screen.picture("servers-delete");
    // Keep has the keyboard.
    desk.press(Key::Return);
    desk.catch_up();
    assert!(!desk.servers(|view| view.get_asks()));
    assert!(desk.app.paths.servers().join(HOME).is_dir());

    let taken = NotStarted::PortTaken(25565, 25566);
    desk.tell(servers::Event::NotStarted(HOME.to_owned(), taken));
    desk.screen.picture("servers-port");
    desk.do_click("Use 25566");
    desk.finish_the_servers_change();
    let properties = desk
        .app
        .paths
        .servers()
        .join(HOME)
        .join("server.properties");
    let properties = std::fs::read_to_string(properties).unwrap();
    assert!(properties.contains("server-port=25566"), "{properties}");
}

#[test]
fn windows_says_what_its_firewall_will_ask() {
    let mut desk = Desk::ready();
    desk.app
        .servers
        .replace(ServersScreen::new(System::Windows));
    write(&desk.app.paths, HOME, "Friends", "1.21.1", "eula");
    desk.open_servers();
    desk.manage();
    desk.do_click("Start");
    assert!(desk.servers(|view| view.get_asks()));
    desk.screen.picture("servers-firewall");
    // Cancel has the keyboard.
    desk.press(Key::Return);
    desk.catch_up();
    assert_eq!(desk.page().status, "Stopped");
}

#[test]
fn a_join_without_an_installation_makes_one() {
    let mut desk = Desk::with_servers(1280, 720, &[(HOME, "Friends", "eula operator open")]);
    desk.tell(servers::Event::State(HOME.to_owned(), State::Running));
    desk.do_click("Join");
    desk.wait_until(|app| app.servers.borrow().question().is_some());
    desk.screen.picture("servers-no-installation");
    desk.do_click("Make an installation for 1.21.1");
    // It is made, and the join goes on to what the player should know first.
    desk.wait_until(|app| app.servers.borrow().question().is_some());
    desk.screen.picture("servers-join-note");
    let made = desk.runtime.block_on(desk.app.store.list()).unwrap();
    let versions = made.iter().filter_map(|entry| match entry {
        Entry::Ready(installation) => Some(installation.minecraft().to_owned()),
        Entry::Unusable { .. } => None,
    });
    assert!(versions.into_iter().any(|version| version == "1.21.1"));
    // The note isn't shown again, whatever the answer.
    desk.finish_the_servers_change();
    desk.do_click("Cancel");
    let saved = desk.app.paths.servers().join(HOME).join("server.toml");
    let saved = std::fs::read_to_string(saved).unwrap();
    assert!(saved.contains("join_note_shown = true"), "{saved}");
}

#[test]
fn the_settings_are_saved_when_the_server_is_stopped() {
    let mut desk = Desk::with_servers(1280, 720, &[(HOME, "Friends", "eula world")]);
    desk.manage();
    desk.do_click("Server settings");
    desk.wait_until(|app| app.servers.borrow().settings().is_some());
    desk.screen.picture("servers-settings");
    let motd = "Message in the server list (motd)";
    desk.click_on(&desk.control_of(motd, AccessibleRole::TextInput));
    desk.press(Key::End);
    desk.press("s");
    desk.catch_up();
    desk.click("Check players' accounts (online mode)");
    desk.catch_up();
    desk.screen.picture("servers-settings-open-door");
    let rows = desk.servers(|view| view.get_settings());
    let mode = rows.iter().find(|row| row.key == "online-mode").unwrap();
    assert!(mode.warning.contains("under any name"), "{}", mode.warning);

    desk.tell(servers::Event::State(HOME.to_owned(), State::Running));
    desk.screen.picture("servers-settings-running");
    let why = desk.servers(|view| view.get_cant_save());
    assert_eq!(why, "Stop the server before changing its settings.");
    let control = desk.control("Check players' accounts (online mode)");
    assert_eq!(control.accessible_enabled(), Some(false));

    desk.tell(servers::Event::State(HOME.to_owned(), ended()));
    desk.app.receive(Message::Servers(servers::Event::Save));
    desk.finish_the_servers_change();
    let properties = desk
        .app
        .paths
        .servers()
        .join(HOME)
        .join("server.properties");
    let properties = std::fs::read_to_string(properties).unwrap();
    assert!(
        properties.contains("motd=A Minecraft Servers\n"),
        "{properties}"
    );
    assert!(properties.contains("online-mode=false"), "{properties}");
}

fn ended() -> State {
    State::Stopped(prism_rust_core::server::Ended {
        reason: prism_rust_core::server::EndReason::Stopped,
        exit: prism_rust_core::launch::process::GameExit::Code(0),
        crash_report: None,
        last_lines: Vec::new(),
    })
}

/// A list longer than the window, and the three pages with the most on them.
#[test]
fn the_smallest_window_holds_the_servers() {
    let mut desk = Desk::with_servers(960, 600, &[]);
    let ids: Vec<String> = (0..12)
        .map(|number| format!("000000{number:02x}"))
        .collect();
    for id in &ids {
        let name = format!("The long evening with everybody from the old school {id}");
        write(&desk.app.paths, id, &name, "1.21.1", "waiting");
    }
    desk.open_servers();
    desk.tell(servers::Event::State(ids[1].clone(), State::Running));
    desk.screen.picture("servers-small-list");
    assert_eq!(desk.server_rows().len(), 12);

    desk.tell(servers::Event::Show(ids[0].clone()));
    let two = ["192.168.1.20", "10.0.0.7"].map(|one| one.parse().unwrap());
    desk.tell(servers::Event::Addresses(two.into()));
    desk.screen.picture("servers-small-page");
    // All of it is inside the window.
    let send = desk.control("Send");
    let bottom = send.absolute_position().y + send.size().height;
    assert!(bottom <= 600.0, "{bottom}");

    desk.tell(servers::Event::Back);
    desk.do_click("New server");
    desk.wait_until(|app| app.servers.borrow().new_form().unwrap().can_pick_version());
    desk.screen.picture("servers-small-form");
    let bottom = |desk: &Desk, label| {
        let control = desk.control(label);
        control.absolute_position().y + control.size().height
    };
    assert!(bottom(&desk, "Create") <= 600.0);

    // The settings are longer than the window, and end in Save.
    desk.do_click("Cancel");
    desk.tell(servers::Event::Show(ids[0].clone()));
    desk.do_click("Server settings");
    desk.wait_until(|app| app.servers.borrow().settings().is_some());
    desk.screen.picture("servers-small-settings");
    assert!(!desk.has("Save"));
    let window = desk.screen.windows.borrow().last().cloned().unwrap();
    window.dispatch_event(WindowEvent::PointerScrolled {
        position: LogicalPosition::new(480.0, 300.0),
        delta_x: 0.0,
        delta_y: -2000.0,
    });
    desk.screen.picture("servers-small-settings-end");
    assert!(bottom(&desk, "Save") <= 600.0);
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod with_java {
    use std::sync::{Mutex, MutexGuard, PoisonError};

    use serde_json::{Value, json};
    use sha1::{Digest as _, Sha1};

    use super::*;

    /// The end of one test's app stops every server of this process, another test's too.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    /// Ids of their own: core knows by id which servers run, for every test at once.
    const CONSOLE: &str = "0000001a";
    const JOINED: &str = "0000001b";
    const VERSION: &str = "1.21.1";
    const JAVA_INDEX: &str = "launchermeta.mojang.com/v1/products/java-runtime/\
        2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";
    /// The server says each command back. The game writes how it was started beside this script and
    /// closes.
    const JAVA: &str = r#"#!/bin/sh
notes="${0%/*}/notes.txt"
case "$*" in
*--initSettings*)
    printf 'online-mode=true\nserver-port=25565\nlevel-name=world\n' > server.properties
    echo 'eula=false' > eula.txt ;;
*"-jar server.jar"*)
    echo '[12:00:01] [Server thread/INFO]: Done (0.5s)! For help, type "help"'
    while read -r line; do
        echo "[12:00:02] [Server thread/INFO]: You said $line"
        if [ "$line" = many ]; then
            for number in $(seq 1 2100); do echo "line $number"; done
        fi
        if [ "$line" = stop ]; then echo saved >> "$notes"; exit 0; fi
    done
    exit 7 ;;
*) echo "game: $*" >> "$notes" ;;
esac
"#;

    impl Desk {
        /// Puts a file where Mojang's would be, and says of it what Mojang's lists say.
        fn offer(&self, place: &str, bytes: &[u8]) -> Value {
            let file = Mock::given(path(format!("/{place}")))
                .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes));
            self.runtime.block_on(file.mount(&self.server));
            let sum = Sha1::digest(bytes);
            let sum: String = sum.iter().map(|byte| format!("{byte:02x}")).collect();
            json!({"url": format!("https://{place}"), "sha1": sum, "size": bytes.len()})
        }

        fn offer_json(&self, place: &str, body: &Value) -> Value {
            self.offer(place, body.to_string().as_bytes())
        }

        fn offer_the_game(&self) {
            let raw = self.offer("piston-data.mojang.com/java", JAVA.as_bytes());
            let file = json!({"type": "file", "executable": true, "downloads": {"raw": raw}});
            let files = json!({"files": {"bin/java": file}});
            let java = self.offer_json("piston-meta.mojang.com/java.json", &files);
            let runtime = json!([{"manifest": java, "version": {"name": "21"}}]);
            let index = json!({"linux": {"java-runtime-delta": runtime}});
            self.offer_json(JAVA_INDEX, &index);

            let none = json!({"objects": {}});
            let mut assets = self.offer_json("piston-meta.mojang.com/17.json", &none);
            assets["id"] = "17".into();
            let client = self.offer("piston-data.mojang.com/client.jar", b"the game");
            let server = self.offer("piston-data.mojang.com/server.jar", b"the server");
            let released = "2024-08-08T12:24:45+00:00";
            let version = json!({
                "id": VERSION, "type": "release", "releaseTime": released,
                "mainClass": "net.minecraft.Main",
                "javaVersion": {"component": "java-runtime-delta", "majorVersion": 21},
                "arguments": {"jvm": [], "game": ["--username", "${auth_player_name}", {
                    "rules": [{
                        "action": "allow", "features": {"is_quick_play_multiplayer": true}
                    }],
                    "value": ["--quickPlayMultiplayer", "${quickPlayMultiplayer}"]
                }]},
                "libraries": [], "assetIndex": assets,
                "downloads": {"client": client, "server": server},
            });
            let mut listed = self.offer_json("piston-meta.mojang.com/1.21.1.json", &version);
            for (key, value) in [("id", VERSION), ("type", "release"), ("time", released)] {
                listed[key] = value.into();
            }
            listed["releaseTime"] = released.into();
            let latest = json!({"release": VERSION, "snapshot": VERSION});
            let list = json!({"latest": latest, "versions": [listed]});
            let place = "piston-meta.mojang.com/mc/game/version_manifest_v2.json";
            self.offer_json(place, &list);
        }

        /// What the scripts wrote down.
        fn notes(&self) -> String {
            let runtimes = self.app.paths.runtimes();
            let mut folders = vec![runtimes];
            while let Some(folder) = folders.pop() {
                for found in std::fs::read_dir(folder).unwrap().flatten() {
                    if found.file_name() == "notes.txt" {
                        return std::fs::read_to_string(found.path()).unwrap();
                    }
                    if found.path().is_dir() {
                        folders.push(found.path());
                    }
                }
            }
            String::new()
        }
    }

    fn turn() -> MutexGuard<'static, ()> {
        ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner)
    }

    impl Desk {
        fn finish_the_game(&mut self) {
            self.receive_until(|event| matches!(event, Event::Exited(_) | Event::Failed(_)));
            let why = self.view(|view| view.get_details());
            assert_eq!(self.view(|view| view.get_problem()), "", "{why}");
        }
    }

    /// So that a server of this computer's own is never in the way.
    fn on_a_free_port(desk: &Desk, id: &str) -> u16 {
        let port = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
        let port = port.local_addr().unwrap().port();
        let change = vec![("server-port".to_owned(), port.to_string())];
        let store = ServerStore::new(&desk.app.paths);
        desk.runtime
            .block_on(store.change_properties(id, change))
            .unwrap();
        port
    }

    #[test]
    fn a_server_is_made_and_its_eula_waits_for_the_player() {
        let _turn = turn();
        let mut desk = Desk::sized(1280, 720);
        desk.offer_the_game();
        desk.open();
        desk.open_servers();
        desk.do_click("New server");
        desk.wait_until(|app| app.servers.borrow().new_form().unwrap().can_pick_version());
        desk.click("Your player name");
        for letter in "Steve".chars() {
            desk.press(letter);
        }
        desk.catch_up();
        desk.screen.picture("servers-form");
        desk.do_click("Create");
        desk.finish_the_servers_change();
        assert_eq!(desk.page().name, "My server");
        assert!(desk.servers(|view| view.get_needs_eula()));
        desk.screen.picture("servers-page-eula");
        let id = desk.page().id;
        let eula = desk.app.paths.servers().join(&*id).join("eula.txt");
        let read = || std::fs::read_to_string(&eula).unwrap();
        assert!(!read().contains("eula=true"), "{}", read());

        // The start is refused until the box is ticked.
        assert!(!desk.control("Start").accessible_enabled().unwrap());
        // Read here, not by the app.
        desk.click("Read Mojang's EULA");
        let page = loop {
            let next = async { tokio::time::timeout(LONG, desk.messages.recv()).await };
            match desk.runtime.block_on(next) {
                Ok(Some(Message::OpenLink(page))) => break page,
                Ok(Some(other)) => desk.app.receive(other),
                _ => panic!("no page was asked for"),
            }
        };
        assert_eq!(page, EULA_LINK);
        desk.do_click("I accept Mojang's Minecraft EULA");
        desk.finish_the_servers_change();
        assert!(read().contains("eula=true"), "{}", read());
        assert!(!desk.servers(|view| view.get_needs_eula()));
        assert!(desk.control("Start").accessible_enabled().unwrap());

        // Ticked in the form, it is accepted when the server is made.
        desk.do_click("All servers");
        desk.do_click("New server");
        desk.wait_until(|app| app.servers.borrow().new_form().unwrap().can_pick_version());
        desk.do_click("I accept Mojang's Minecraft EULA");
        desk.screen.picture("servers-form-ticked");
        desk.do_click("Create");
        desk.finish_the_servers_change();
        assert!(!desk.servers(|view| view.get_needs_eula()));
    }

    #[test]
    fn the_console_shows_the_server_and_the_end_of_the_app_stops_it() {
        let _turn = turn();
        let mut desk = Desk::sized(1280, 720);
        desk.offer_the_game();
        write(&desk.app.paths, CONSOLE, "Friends", VERSION, "eula world");
        on_a_free_port(&desk, CONSOLE);
        desk.open();
        desk.open_servers();
        desk.manage();
        desk.do_click("Start");
        assert_eq!(desk.page().status, "Starting");
        desk.wait_for("Running");
        desk.click("Command");
        for letter in "list".chars() {
            desk.press(letter);
        }
        desk.press(Key::Return);
        desk.catch_up();
        assert_eq!(desk.servers(|view| view.get_command()), "");
        let said = |app: &App, words: &str| {
            let window = app.window.borrow();
            let view = window.as_ref().unwrap().global::<ServersView>();
            let lines = view.get_console();
            lines.iter().any(|line| line.ends_with(words))
        };
        desk.wait_until(|app| said(app, "You said list"));

        // An unknown rule is refused, and what was typed stays.
        desk.servers(|view| view.set_command("say one\nsay two".into()));
        desk.do_click("Send");
        assert_ne!(desk.servers(|view| view.get_refusal()), "");
        // Not this computer's own.
        let address = "192.168.1.20".parse().unwrap();
        desk.tell(servers::Event::Addresses(vec![address]));
        desk.screen.picture("servers-console");

        // The newest 2,000 lines, whose last is on the screen.
        desk.servers(|view| view.set_command("many".into()));
        desk.do_click("Send");
        desk.wait_until(|app| said(app, "line 2100"));
        let newest: Vec<String> = (101..=2100)
            .map(|number| format!("line {number}"))
            .collect();
        let printed = desk.printed();
        let differs = printed
            .iter()
            .zip(&newest)
            .find(|(shown, line)| shown != line);
        assert_eq!((printed.len(), differs), (2000, None));
        // The list first learns how long it is.
        desk.screen.picture("servers-console-full");
        desk.screen.picture("servers-console-full");
        assert!(desk.has("line 2100"), "the console is at its end");
        assert!(!desk.has("line 101"));

        // Neither the page nor the window keeps it running.
        desk.app.close_window();
        assert!(desk.app.window.borrow().is_none());
        desk.app.open_window().unwrap();
        assert_eq!(desk.page().status, "Running");
        assert_eq!(desk.printed().len(), 2000, "the console is read again");

        desk.runtime.block_on(desk.app.stop_servers());
        assert_eq!(desk.notes(), "saved\n");
    }

    #[test]
    fn a_join_starts_the_game_on_the_servers_port_and_the_next_game_joins_nothing() {
        let _turn = turn();
        let mut desk = Desk::sized(1280, 720);
        desk.offer_the_game();
        write_installations(&desk.app.paths, &[("00000001", "Plain", VERSION)]);
        let more = "eula world open";
        write(&desk.app.paths, JOINED, "Friends", VERSION, more);
        let port = on_a_free_port(&desk, JOINED);
        desk.open();
        // For the players' build. Nobody is asked about a token that is good for a while.
        let mut player = signed_in("Birch_Wood", CLIENT);
        player.expires_at = std::time::SystemTime::now() + Duration::from_secs(86_400);
        desk.do_click("Accounts");
        desk.do_click("Add Microsoft account");
        desk.flow.say(News::Ended(Ok(player)));
        desk.finish_the_change();
        desk.open_servers();
        desk.do_click("Start");
        desk.wait_until(|app| app.servers.borrow().rows()[0].can_join);
        desk.do_click("Join");
        desk.finish_the_game();
        let notes = desk.notes();
        let joined = format!("--quickPlayMultiplayer localhost:{port}");
        assert!(notes.trim_end().ends_with(&joined), "{notes}");

        desk.app.receive(Message::PlayThis("00000001".to_owned()));
        desk.finish_the_game();
        let notes = desk.notes();
        assert_eq!(notes.matches("game: ").count(), 2, "{notes}");
        assert_eq!(notes.matches("quickPlay").count(), 1, "{notes}");
        desk.runtime.block_on(desk.app.stop_servers());
        assert!(desk.notes().ends_with("saved\n"));
    }
}
