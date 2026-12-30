use prism_rust_core::launch::process::GameExit;
use prism_rust_core::mods::{Fit, ModInfo};
use prism_rust_core::paths::DataPaths;
use prism_rust_core::server::mods::{LeftOut, SaidBy, ServerMod, ServerSide, Why};
use prism_rust_core::server::{
    CrashCause, Ended, LoadCrash, NewServer, Pattern, Server, ServerStore, Unusable,
};

use super::*;
use crate::screens::installations::tests::entries;

const HOME: &str = "0000000a";
/// As 1.21.1 writes it, without the lines no screen shows.
const PROPERTIES: &str = "difficulty=easy\ngamemode=survival\nlevel-name=world\nlevel-seed=\n\
    max-players=20\nmotd=A Minecraft Server\nonline-mode=true\npvp=true\nserver-port=25565\n\
    simulation-distance=10\nview-distance=10\n";

/// A server as core leaves it on disk. `more` names what else there is: "eula" that is accepted, a
/// "world", an "operator" or one who is "waiting", "open" for a server that checks no accounts, and
/// "fabric" for its loader.
pub fn write(paths: &DataPaths, id: &str, name: &str, version: &str, more: &str) {
    let store = ServerStore::new(paths);
    let folder = store.folder(id);
    std::fs::create_dir_all(&folder).unwrap();
    let text = format!(
        "format_version = 1\nname = \"{name}\"\nport = 25565\n{}\n[[components]]\n\
         uid = \"net.minecraft\"\nversion = \"{version}\"\n",
        if more.contains("waiting") {
            "pending_op = \"Steve\""
        } else {
            ""
        }
    );
    let loader = "[[components]]\nuid = \"net.fabricmc.fabric-loader\"\nversion = \"0.16.10\"\n";
    let loader = if more.contains("fabric") { loader } else { "" };
    std::fs::write(folder.join("server.toml"), text + loader).unwrap();
    let mut properties = PROPERTIES.to_owned();
    if more.contains("open") {
        properties = properties.replace("online-mode=true", "online-mode=false");
    }
    std::fs::write(folder.join("server.properties"), properties).unwrap();
    if more.contains("eula") {
        std::fs::write(folder.join("eula.txt"), "eula=true\n").unwrap();
    }
    if more.contains("world") {
        std::fs::create_dir_all(folder.join("world")).unwrap();
    }
    if more.contains("operator") {
        std::fs::write(folder.join("ops.json"), r#"[{"name": "Steve"}]"#).unwrap();
    }
}

fn known(id: &str) -> Known {
    let new = NewServer {
        name: "Friends".to_owned(),
        minecraft: "1.21.1".to_owned(),
        loader: None,
        memory_mb: None,
        port: 25565,
        operator: Some("Steve".to_owned()),
    };
    let mut server = Server::new(new).unwrap();
    server.id = id.to_owned();
    Known {
        server,
        has_eula: true,
        is_new: false,
        checks_accounts: true,
        has_operator: true,
    }
}

/// With one server on this system, and a player who owns the game.
fn screen(system: System, known: Known) -> ServersScreen {
    let mut screen = ServersScreen::new(system);
    screen.set_player(Some(Player {
        name: "Steve".to_owned(),
        is_offline: false,
    }));
    assert_eq!(
        screen.handle(Event::Listed(Ok(vec![Listed::Ready(known)]))),
        []
    );
    screen
}

/// Whose server runs, with these installations.
fn running(known: Known, installations: &[(&str, &str, &str)]) -> ServersScreen {
    let mut screen = screen(System::Linux, known);
    screen.handle(Event::Installations {
        entries: entries(installations),
        made: false,
    });
    screen.handle(Event::State(HOME.to_owned(), State::Running));
    screen
}

/// Joins, with what is on disk at that moment.
fn join(screen: &mut ServersScreen, known: Known) -> Vec<Effect> {
    let id = known.server.id.clone();
    assert_eq!(screen.handle(Event::Join(id.clone())), [Effect::Look(id)]);
    screen.handle(Event::Looked {
        known: Ok(known),
        picked: None,
    })
}

fn question(screen: &ServersScreen) -> String {
    screen
        .question()
        .map(|asked| asked.text)
        .unwrap_or_default()
}

fn problem(screen: &ServersScreen) -> String {
    screen
        .problem()
        .map(|failure| failure.words)
        .unwrap_or_default()
}

fn plays(installation: &str) -> [Effect; 1] {
    [Effect::Join {
        installation: installation.to_owned(),
        port: 25565,
    }]
}

const FITTING: [(&str, &str, &str); 3] = [
    ("00000001", "Old", "1.20.1"),
    ("00000002", "With mods", "1.21.1 with Fabric 0.16.10"),
    ("00000003", "Plain", "1.21.1"),
];

#[test]
fn a_server_that_isnt_stopped_isnt_deleted() {
    let mut screen = screen(System::Linux, known(HOME));
    let delete = || Event::AskDelete(HOME.to_owned());
    for state in [State::Starting, State::Running, State::Stopping] {
        screen.handle(Event::State(HOME.to_owned(), state));
        assert_eq!(screen.handle(delete()), []);
        assert_eq!(question(&screen), "");
        let words = "Friends: Stop the server before deleting it.";
        assert_eq!(problem(&screen), words);
    }

    let ended = Ended {
        reason: EndReason::Stopped,
        exit: GameExit::Code(0),
        crash_report: None,
        last_lines: Vec::new(),
        crash: None,
    };
    screen.handle(Event::State(HOME.to_owned(), State::Stopped(ended)));
    screen.handle(delete());
    assert_eq!(
        question(&screen),
        "Delete Friends? Its worlds are deleted too."
    );
    assert_eq!(screen.handle(Event::No), []);
    assert_eq!(screen.handle(Event::Yes), [], "the answer was Keep");
    screen.handle(delete());
    let change = Change::Delete(HOME.to_owned());
    assert_eq!(screen.handle(Event::Yes), [Effect::Change(change)]);
}

#[test]
fn windows_firewall_is_told_before_a_first_start_only() {
    let start = || Event::Start(HOME.to_owned());
    let starts = [Effect::Start(HOME.to_owned())];
    let new = || Known {
        is_new: true,
        ..known(HOME)
    };

    let mut on_windows = screen(System::Windows, new());
    assert_eq!(on_windows.handle(start()), []);
    let note = question(&on_windows);
    assert!(
        note.contains("Tick Private networks and press Allow."),
        "{note}"
    );
    assert_eq!(on_windows.rows()[0].status, "Stopped");
    assert_eq!(on_windows.handle(Event::Yes), starts);
    assert_eq!(on_windows.rows()[0].status, "Starting");

    for (system, known) in [(System::Windows, known(HOME)), (System::Linux, new())] {
        let mut screen = screen(system, known);
        assert_eq!(screen.handle(start()), starts, "{system:?}");
        assert_eq!(question(&screen), "");
    }
}

#[test]
fn the_join_note_comes_once_and_only_for_an_operator() {
    let mut screen = running(known(HOME), &FITTING);
    let shown = Change::NoteShown(HOME.to_owned());
    assert_eq!(join(&mut screen, known(HOME)), [Effect::Change(shown)]);
    let note = question(&screen);
    assert!(note.contains("/whitelist add <name>"), "{note}");
    assert_eq!(screen.handle(Event::Yes), plays("00000003"));

    let mut read = known(HOME);
    read.server.join_note_shown = true;
    assert_eq!(join(&mut screen, read), plays("00000003"));

    let no_operator = Known {
        has_operator: false,
        ..known(HOME)
    };
    assert_eq!(join(&mut screen, no_operator), plays("00000003"));
    assert_eq!(question(&screen), "");
}

#[test]
fn a_join_plays_an_installation_of_the_servers_version() {
    let mut read = known(HOME);
    read.server.join_note_shown = true;
    let mut screen = running(read.clone(), &FITTING);
    let mut joined_with = |picked: &str| {
        screen.handle(Event::Looked {
            known: Ok(read.clone()),
            picked: Some(picked.to_owned()),
        })
    };
    assert_eq!(joined_with("00000002"), plays("00000002"));
    assert_eq!(joined_with("00000001"), plays("00000003"));

    // Without one, it is made and then played.
    let mut screen = running(read.clone(), &FITTING[..1]);
    assert_eq!(join(&mut screen, read.clone()), []);
    let asked = screen.question().unwrap();
    assert_eq!(asked.yes, "Make an installation for 1.21.1");
    let make = Effect::MakeInstallation("1.21.1".to_owned());
    assert_eq!(screen.handle(Event::Yes), [make]);
    assert!(!screen.rows()[0].can_join, "one is on its way");
    let made = |made| Event::Installations {
        entries: entries(&FITTING),
        made,
    };
    assert_eq!(screen.handle(made(false)), []);
    let look = Effect::Look(HOME.to_owned());
    assert_eq!(screen.handle(made(true)), [look]);
    let looked = Event::Looked {
        known: Ok(read),
        picked: None,
    };
    assert_eq!(screen.handle(looked), plays("00000003"));
}

#[test]
fn an_offline_profile_doesnt_join_a_server_that_checks_accounts() {
    let mut read = known(HOME);
    read.server.join_note_shown = true;
    let mut screen = running(read.clone(), &FITTING);
    screen.set_player(Some(Player {
        name: "Steve".to_owned(),
        is_offline: true,
    }));
    assert_eq!(join(&mut screen, read.clone()), []);
    let words = "Friends: This server checks accounts. Turn off online mode to join with the offline \
        profile.";
    assert_eq!(problem(&screen), words);
    let open = Known {
        checks_accounts: false,
        ..read
    };
    assert_eq!(join(&mut screen, open), plays("00000003"));
}

#[test]
fn only_a_running_server_can_be_joined() {
    let mut screen = running(known(HOME), &FITTING);
    assert!(screen.rows()[0].can_join);
    screen.set_game_starts(true);
    assert!(!screen.rows()[0].can_join);
    screen.set_game_starts(false);
    for state in [State::Starting, State::Stopping] {
        screen.handle(Event::State(HOME.to_owned(), state));
        assert!(!screen.rows()[0].can_join);
        assert_eq!(screen.handle(Event::Join(HOME.to_owned())), []);
    }
}

#[test]
fn a_taken_port_offers_the_next_one_and_the_start_goes_on() {
    let mut screen = screen(System::Linux, known(HOME));
    screen.handle(Event::Start(HOME.to_owned()));
    let taken = NotStarted::PortTaken(25565, 25566);
    screen.handle(Event::NotStarted(HOME.to_owned(), taken));
    assert_eq!(screen.rows()[0].status, "Stopped");
    let asked = screen.question().unwrap();
    assert_eq!(
        asked.text,
        "Port 25565 is already in use. Use 25566 instead?"
    );
    assert_eq!(asked.yes, "Use 25566");
    let change = Change::UsePort(HOME.to_owned(), 25566);
    assert_eq!(screen.handle(Event::Yes), [Effect::Change(change.clone())]);
    let start = [Effect::Start(HOME.to_owned())];
    assert_eq!(
        screen.handle(Event::Changed(change, Ok(Done::Changed))),
        start
    );
}

#[test]
fn a_server_without_the_eula_shows_its_page_instead_of_starting() {
    let mut new = known(HOME);
    new.has_eula = false;
    let mut screen = screen(System::Windows, new);
    let effects = screen.handle(Event::Start(HOME.to_owned()));
    assert_eq!(effects, [Effect::FindAddresses]);
    assert_eq!(problem(&screen), EULA_NEEDED);
    assert!(screen.server().unwrap().needs_eula);
    let accept = Change::AcceptEula(HOME.to_owned());
    assert_eq!(screen.handle(Event::AcceptEula), [Effect::Change(accept)]);
}

#[test]
fn stop_is_shown_at_once_and_the_reason_of_another_end_is_told() {
    let mut screen = screen(System::Linux, known(HOME));
    screen.handle(Event::Start(HOME.to_owned()));
    let stop = [Effect::Stop(HOME.to_owned())];
    assert_eq!(screen.handle(Event::Stop(HOME.to_owned())), stop);
    // It says that it runs before it hears of the stop.
    screen.handle(Event::State(HOME.to_owned(), State::Running));
    assert_eq!(screen.rows()[0].status, "Stopping");

    let ended = |reason| Ended {
        reason,
        exit: GameExit::Code(1),
        crash_report: None,
        last_lines: Vec::new(),
        crash: None,
    };
    let ended = State::Stopped(ended(EndReason::OutOfMemory));
    let effects = screen.handle(Event::State(HOME.to_owned(), ended));
    assert_eq!(effects, [Effect::Read]);
    assert_eq!(screen.rows()[0].status, "Stopped");
    let why = EndReason::OutOfMemory.sentence();
    assert_eq!(problem(&screen), format!("Friends: {why}"));
}

#[test]
fn every_address_that_may_be_it_is_told_with_the_port_only_when_needed() {
    let address = |system, port, addresses: &[&str]| {
        let mut known = known(HOME);
        known.server.port = port;
        let mut screen = screen(system, known);
        screen.handle(Event::Show(HOME.to_owned()));
        let addresses = addresses.iter().map(|one| one.parse().unwrap()).collect();
        screen.handle(Event::Addresses(addresses));
        let page = screen.server().unwrap();
        (page.address, page.firewall)
    };
    let (words, firewall) = address(System::Linux, 25565, &["192.168.1.20"]);
    assert_eq!(words, "Friends on your network join with 192.168.1.20.");
    let open = "If a firewall (ufw or firewalld) is on, open port 25565 so friends can join.";
    assert_eq!(firewall, open);
    let (words, firewall) = address(System::Windows, 25570, &["192.168.1.20", "10.0.0.7"]);
    let both = "Friends on your network join with 192.168.1.20:25570 or 10.0.0.7:25570.";
    assert_eq!((&*words, &*firewall), (both, ""));
    let (words, firewall) = address(System::Linux, 25565, &[]);
    assert_eq!(words, messages::NO_HOME_NETWORK);
    assert_eq!(firewall, "");
}

fn versions() -> Versions {
    let manifest = include_str!("../../../../core/tests/fixtures/version_manifest_v2.json");
    let manifest: prism_rust_core::meta::manifest::VersionManifest =
        serde_json::from_str(manifest).unwrap();
    manifest.into()
}

#[test]
fn a_new_server_takes_the_latest_release_and_no_eula_by_itself() {
    let mut screen = screen(System::Linux, known(HOME));
    assert_eq!(screen.handle(Event::New), [Effect::LoadVersions]);
    assert_eq!(screen.handle(Event::Create), [], "no version yet");
    screen.handle(Event::Versions(Ok(versions())));
    let form = screen.new_form().unwrap();
    let latest = form.versions()[0].id.clone();
    assert_eq!(form.version(), latest);
    assert_eq!((form.operator(), form.makes_operator()), ("Steve", true));
    assert!(!form.accepts_eula());

    screen.handle(Event::Rename("  Friends ".to_owned()));
    screen.handle(Event::NameOperator("no spaces".to_owned()));
    assert_eq!(screen.handle(Event::Create), []);
    assert_ne!(screen.new_form().unwrap().operator_problem(), "");
    screen.handle(Event::MakeOperator(false));
    screen.handle(Event::PickMemory("4096".to_owned()));
    let wanted = Wanted {
        server: NewServer {
            name: "Friends".to_owned(),
            minecraft: latest,
            loader: None,
            memory_mb: Some(4096),
            port: 25565,
            operator: None,
        },
        origin: Origin::Nothing,
        with_snapshots: false,
        accepts_eula: false,
    };
    let create = Change::Create(wanted);
    assert_eq!(
        screen.handle(Event::Create),
        [Effect::Change(create.clone())]
    );
    assert_eq!(screen.handle(Event::Leave), [Effect::CancelCreate]);
    screen.handle(Event::Changed(create, Ok(Done::Cancelled)));
    assert!(screen.new_form().is_some(), "what was typed stays");
    assert_eq!(screen.creating(), "");
}

/// With the settings open, of a server with these.
fn settings_of(properties: &str) -> ServersScreen {
    let mut screen = screen(System::Linux, known(HOME));
    screen.handle(Event::Show(HOME.to_owned()));
    let read = [Effect::ReadSettings(HOME.to_owned())];
    assert_eq!(screen.handle(Event::OpenSettings), read);
    screen.handle(Event::Settings {
        id: HOME.to_owned(),
        read: Ok(Properties::parse(properties.as_bytes())),
    });
    screen
}

fn set(screen: &mut ServersScreen, key: &str, value: &str) {
    let (key, value) = (key.to_owned(), value.to_owned());
    screen.handle(Event::Set { key, value });
}

#[test]
fn only_changed_settings_are_saved_and_only_of_a_stopped_server() {
    let mut screen = settings_of(PROPERTIES);
    set(&mut screen, "max-players", "eight");
    assert_eq!(screen.handle(Event::Save), []);
    let players = |screen: &ServersScreen| {
        let fields = &screen.settings().unwrap().fields;
        let field = fields.iter().find(|field| field.key == "max-players");
        field.unwrap().problem.clone()
    };
    assert_eq!(
        players(&screen),
        "max-players is a number from 1 to 2147483647."
    );

    set(&mut screen, "max-players", " 8 ");
    set(&mut screen, "gamemode", "creative");
    set(&mut screen, "pvp", "false");
    screen.handle(Event::State(HOME.to_owned(), State::Running));
    assert_eq!(screen.handle(Event::Save), []);
    assert_eq!(
        problem(&screen),
        "Stop the server before changing its settings."
    );
    screen.forget_run(HOME);
    let pair = |key: &str, value: &str| (key.to_owned(), value.to_owned());
    let changes = Changes {
        properties: vec![pair("gamemode", "creative"), pair("max-players", "8")],
        pvp: Some(false),
        memory_mb: None,
    };
    let save = Change::Save(HOME.to_owned(), changes);
    let mut effects = screen.handle(Event::Save);
    if let [Effect::Change(Change::Save(_, changes))] = &mut effects[..] {
        changes.properties.sort();
    }
    assert_eq!(effects, [Effect::Change(save)]);
}

#[test]
fn pvp_is_a_switch_or_a_rule_of_the_running_game() {
    let screen = settings_of(PROPERTIES);
    assert!(!screen.settings().unwrap().has_pvp_rule());

    let mut screen = settings_of(&PROPERTIES.replace("pvp=true\n", ""));
    let form = screen.settings().unwrap();
    assert!(form.has_pvp_rule());
    assert!(form.fields.iter().all(|field| field.key != "pvp"));
    let turn = [Effect::TurnPvp(HOME.to_owned(), false)];
    assert_eq!(screen.handle(Event::TurnPvp(false)), turn);
}

#[test]
fn settings_show_words_for_old_numbers_and_warn_of_open_doors() {
    let old = PROPERTIES.replace("gamemode=survival", "gamemode=1");
    let mut screen = settings_of(&old);
    let field = |screen: &ServersScreen, key| {
        let fields = &screen.settings().unwrap().fields;
        fields.iter().find(|field| field.key == key).cloned()
    };
    assert_eq!(field(&screen, "gamemode").unwrap().text(), "Creative");
    assert_eq!(field(&screen, "online-mode").unwrap().warning(), "");
    set(&mut screen, "online-mode", "false");
    let warning = field(&screen, "online-mode").unwrap().warning();
    assert!(warning.contains("under any name"), "{warning}");
}

#[test]
fn what_is_on_disk_says_whether_it_ever_ran_and_who_gets_in() {
    let folder = tempfile::tempdir().unwrap();
    let paths = DataPaths::current(Some(folder.path().to_owned())).unwrap();
    write(&paths, "0000000a", "New", "1.21.1", "waiting");
    write(
        &paths,
        "0000000b",
        "Played",
        "1.21.1",
        "eula world operator",
    );
    write(&paths, "0000000c", "Empty", "1.21.1", "eula world open");
    let store = ServerStore::new(&paths);
    std::fs::create_dir_all(store.folder("0000000d")).unwrap();
    std::fs::write(store.folder("0000000d").join("server.toml"), "name =").unwrap();
    // `create` leaves a log of its own.
    std::fs::create_dir_all(store.folder("0000000a").join("logs")).unwrap();
    std::fs::write(store.folder("0000000a").join("logs/latest.log"), "Loading").unwrap();
    std::fs::write(store.folder("0000000c").join("ops.json"), "[]").unwrap();

    let runtime = tokio::runtime::Runtime::new().unwrap();
    let listed = runtime.block_on(known::read_all(&store)).unwrap();
    let mut facts = Vec::new();
    for one in &listed {
        if let Listed::Ready(known) = one {
            let access = (known.checks_accounts, known.has_operator);
            facts.push((&*known.server.id, known.has_eula, known.is_new, access));
        }
    }
    facts.sort_unstable();
    let expected = [
        ("0000000a", false, true, (true, true)),
        ("0000000b", true, false, (true, true)),
        ("0000000c", true, false, (false, false)),
    ];
    assert_eq!(facts, expected);
    let damaged = Listed::Unusable {
        id: "0000000d".to_owned(),
        why: Unusable::Damaged,
    };
    assert!(listed.contains(&damaged), "{listed:?}");
}

#[test]
fn the_players_panel_follows_its_server_and_leaves_to_its_page() {
    let mut screen = running(known(HOME), &[]);
    let read = || Effect::ReadPlayers(HOME.to_owned());
    screen.handle(Event::Show(HOME.to_owned()));
    assert_eq!(screen.handle(Event::OpenPlayers), [read()]);
    assert_eq!(screen.listens_to(), Some(HOME));
    let (_, row, status) = screen.players().unwrap();
    assert_eq!((&*row.name, status), ("Friends", Status::Running));

    // With the details of what went wrong, until the next order.
    let failure = Failure {
        words: "The lists can't be read.".to_owned(),
        details: "ops.json".to_owned(),
    };
    screen.handle(Event::Players(players::Event::Read {
        id: HOME.to_owned(),
        lists: Err(failure),
    }));
    assert_eq!(problem(&screen), "The lists can't be read.");
    let online = Event::Players(players::Event::Pick(players::Tab::Online));
    let ask = Effect::Order(HOME.to_owned(), Order::WhoIsOnline);
    assert_eq!(screen.handle(online), [ask]);
    assert_eq!(problem(&screen), "");

    let ended = State::Stopped(Ended {
        reason: EndReason::Stopped,
        exit: GameExit::Code(0),
        crash_report: None,
        last_lines: Vec::new(),
        crash: None,
    });
    let effects = screen.handle(Event::State(HOME.to_owned(), ended));
    assert_eq!(effects, [Effect::Read, read()]);
    assert_eq!(screen.handle(Event::Leave), [Effect::FindAddresses]);
    assert_eq!(screen.page(), Some(HOME));
}

/// Windows asks about the network at the first start, whatever the player set before it.
#[test]
fn a_server_whose_players_were_set_before_its_first_start_is_still_new() {
    let dir = tempfile::tempdir().unwrap();
    let paths = DataPaths::current(Some(dir.path().to_owned())).unwrap();
    write(&paths, HOME, "Friends", "1.21.1", "eula operator");
    let store = ServerStore::new(&paths);
    let mut runtime = tokio::runtime::Builder::new_current_thread();
    let runtime = runtime.build().unwrap();
    let is_new = || {
        let known = runtime.block_on(known::read(&store, HOME)).unwrap();
        assert!(known.has_operator);
        known.is_new
    };
    assert!(is_new());
    // The launcher never writes this one, and the server does at its first start.
    std::fs::write(store.folder(HOME).join("banned-ips.json"), "[]").unwrap();
    assert!(!is_new());
}

/// The same server with a loader on it.
fn with_loader(kind: LoaderKind, version: &str) -> Known {
    let mut known = known(HOME);
    known.server = {
        let new = NewServer {
            name: "Friends".to_owned(),
            minecraft: "1.21.1".to_owned(),
            loader: Some((kind, version.to_owned())),
            memory_mb: None,
            port: 25565,
            operator: None,
        };
        let mut server = Server::new(new).unwrap();
        server.id = HOME.to_owned();
        server
    };
    known.has_operator = false;
    known
}

#[test]
fn a_loader_server_is_joined_only_with_the_very_same_loader() {
    let server = with_loader(LoaderKind::Fabric, "0.16.10");
    let mut screen = running(
        server.clone(),
        &[
            ("00000001", "Plain", "1.21.1"),
            ("00000002", "Newer loader", "1.21.1 with Fabric 0.17.0"),
            ("00000003", "Older game", "1.21 with Fabric 0.16.10"),
            ("00000004", "Same", "1.21.1 with Fabric 0.16.10"),
            ("00000005", "Same again", "1.21.1 with Fabric 0.16.10"),
        ],
    );
    let note = &screen.rows()[0].note;
    assert_eq!(note, "Version 1.21.1, Fabric 0.16.10, port 25565");
    assert_eq!(join(&mut screen, server.clone()), plays("00000004"));
    // The one that is picked on Play goes first, and only if it can join.
    for (picked, plays_on) in [("00000005", "00000005"), ("00000002", "00000004")] {
        screen.handle(Event::Join(HOME.to_owned()));
        let looked = Event::Looked {
            known: Ok(server.clone()),
            picked: Some(picked.to_owned()),
        };
        assert_eq!(screen.handle(looked), plays(plays_on));
    }

    let quilts = with_loader(LoaderKind::Quilt, "0.30.1");
    let mut screen = running(quilts.clone(), &FITTING);
    assert_eq!(join(&mut screen, quilts), []);
    let words = "Friends: Join needs an installation with Quilt 0.30.1 for Minecraft 1.21.1. The one \
                 this server came from works.";
    assert_eq!(problem(&screen), words);
    assert_eq!(question(&screen), "", "none is made for it");
}

fn listed(versions: &[&str]) -> Vec<LoaderVersion> {
    let all = versions.iter().map(|version| LoaderVersion {
        version: (*version).to_owned(),
        stable: false,
    });
    all.collect()
}

fn choice_ids(choices: &[Choice]) -> Vec<&str> {
    choices.iter().map(|choice| &*choice.id).collect()
}

#[test]
fn a_new_server_offers_the_loaders_this_build_makes_servers_with() {
    let mut screen = screen(System::Linux, known(HOME));
    screen.handle(Event::New);
    screen.handle(Event::Versions(Ok(versions())));
    screen.handle(Event::PickVersion("1.21.1".to_owned()));
    let form = screen.new_form().unwrap();
    let [fabric, quilt, forge, neoforge] = LoaderKind::ALL.map(LoaderKind::uid);
    let kinds = form.loader.kinds();
    assert_eq!(choice_ids(&kinds), ["", fabric, quilt, forge, neoforge]);
    for (game, offered) in [
        ("1.20", &["", fabric, quilt, forge][..]),
        ("1.16.5", &["", fabric, quilt, forge]),
    ] {
        screen.handle(Event::PickVersion(game.to_owned()));
        let kinds = screen.new_form().unwrap().loader.kinds();
        assert_eq!(choice_ids(&kinds), offered, "{game}");
    }
    screen.handle(Event::PickVersion("1.21.1".to_owned()));
    let form = screen.new_form().unwrap();
    assert_eq!(form.memory(8192).choices[0].text, "2 GB (default)");

    let game = || "1.21.1".to_owned();
    let asked = screen.handle(Event::PickLoader(fabric.to_owned()));
    assert_eq!(asked, [Effect::LoadLoader(LoaderKind::Fabric, game())]);
    assert!(!screen.can_create(), "which version of it isn't known yet");
    screen.handle(Event::LoaderVersions {
        kind: LoaderKind::Fabric,
        game: game(),
        listed: Ok(listed(&["0.17.0", "0.16.10"])),
    });
    let form = screen.new_form().unwrap();
    assert_eq!(form.loader.version(), "0.17.0");
    assert_eq!(form.memory(8192).choices[0].text, "4 GB (default)");
    screen.handle(Event::PickLoaderVersion("0.16.10".to_owned()));
    let Some(Effect::Change(Change::Create(wanted))) = screen.handle(Event::Create).pop() else {
        panic!("nothing is made");
    };
    let loader = Some((LoaderKind::Fabric, "0.16.10".to_owned()));
    assert_eq!(
        (wanted.server.minecraft, wanted.server.loader),
        (game(), loader)
    );
}

#[test]
fn a_loader_without_a_version_for_the_game_makes_no_server() {
    let mut screen = screen(System::Linux, known(HOME));
    screen.handle(Event::New);
    screen.handle(Event::Versions(Ok(versions())));
    screen.handle(Event::PickVersion("1.21.1".to_owned()));
    screen.handle(Event::PickLoader(LoaderKind::Quilt.uid().to_owned()));
    let failed = Failure::plain("No answer.");
    let versions_of_quilt = |listed| Event::LoaderVersions {
        kind: LoaderKind::Quilt,
        game: "1.21.1".to_owned(),
        listed,
    };
    screen.handle(versions_of_quilt(Err(failed)));
    let loader = &screen.new_form().unwrap().loader;
    assert_eq!(
        (&*loader.problem(), loader.can_retry()),
        ("No answer.", true)
    );
    let asks_again = [Effect::LoadLoader(LoaderKind::Quilt, "1.21.1".to_owned())];
    assert_eq!(screen.handle(Event::RetryLoader), asks_again);
    screen.handle(versions_of_quilt(Ok(Vec::new())));
    assert_ne!(screen.new_form().unwrap().loader.problem(), "");
    assert_eq!(screen.handle(Event::Create), []);
}

#[test]
fn a_server_from_an_installation_takes_its_version_and_loader() {
    let mut screen = screen(System::Linux, known(HOME));
    let installations = [
        ("00000001", "With mods", "1.21.1 with Fabric 0.16.10"),
        ("00000002", "Old", "1.16.5 with NeoForge 21.1.1"),
        ("00000003", "Neo", "1.21.1 with NeoForge 21.1.1"),
    ];
    let told = |installations: &[_]| Event::Installations {
        entries: entries(installations),
        made: false,
    };
    screen.handle(told(&installations));
    screen.handle(Event::New);
    screen.handle(Event::Versions(Ok(versions())));
    screen.handle(Event::MakeOf(MadeOf::Installation));
    assert!(!screen.can_create(), "none is picked");
    screen.handle(Event::PickInstallation("00000002".to_owned()));
    let words = "This version of Prism Rust can't make NeoForge servers for Minecraft 1.16.5 yet.";
    assert_eq!(screen.new_form().unwrap().installation_problem(), words);
    assert_eq!(screen.handle(Event::Create), []);

    screen.handle(Event::PickInstallation("00000003".to_owned()));
    assert_eq!(screen.new_form().unwrap().installation_problem(), "");
    assert!(screen.can_create());
    screen.handle(Event::PickInstallation("00000001".to_owned()));
    assert_eq!(screen.new_form().unwrap().name(), "With mods");
    let Some(Effect::Change(Change::Create(wanted))) = screen.handle(Event::Create).pop() else {
        panic!("nothing is made");
    };
    assert_eq!(wanted.origin, Origin::Installation("00000001".to_owned()));
    let loader = Some((LoaderKind::Fabric, "0.16.10".to_owned()));
    let server = wanted.server.clone();
    assert_eq!((&*server.minecraft, server.loader), ("1.21.1", loader));
    screen.handle(Event::Changed(Change::Create(wanted), Ok(Done::Cancelled)));

    // Its folder is gone, and with it what would be copied.
    screen.handle(told(&installations[1..]));
    assert_eq!(screen.handle(Event::Create), []);
}

#[test]
fn what_wasnt_put_on_a_new_server_is_the_first_thing_to_read() {
    let mut screen = screen(System::Linux, with_loader(LoaderKind::Fabric, "0.16.10"));
    screen.handle(Event::New);
    screen.handle(Event::Versions(Ok(versions())));
    let made = screen.handle(Event::Create).pop();
    let Some(Effect::Change(change)) = made else {
        panic!("nothing is made");
    };
    let notes = Notes {
        left_out: vec![LeftOut {
            file: "zoom.jar".to_owned(),
            why: Why::ForPlayers(SaidBy::Modrinth),
        }],
        unsure: vec!["silent.jar".to_owned()],
    };
    let done = Done::Made(HOME.to_owned(), notes);
    let reads = [Effect::ReadMods(HOME.to_owned(), 1)];
    assert_eq!(screen.handle(Event::Changed(change, Ok(done))), reads);
    let sentences = |screen: &ServersScreen| {
        let lines = screen.mod_lines().into_iter().map(|line| line.sentence);
        lines.collect::<Vec<_>>()
    };
    let told = [
        "zoom.jar was left out. Only for the game window, says Modrinth.",
        "Prism Rust couldn't tell if silent.jar works on a server.",
    ];
    assert_eq!(sentences(&screen), told);
    // To its page and back.
    screen.handle(Event::Leave);
    assert_eq!(screen.page(), Some(HOME));
    screen.handle(Event::OpenMods);
    assert_eq!(sentences(&screen), told);
}

fn server_mod(file: &str, side: ServerSide) -> ServerMod {
    let name = file.trim_end_matches(".disabled").trim_end_matches(".jar");
    ServerMod {
        info: ModInfo {
            file_name: file.to_owned(),
            enabled: !file.ends_with(".disabled"),
            name: name.to_owned(),
            version: Some("1.0".to_owned()),
            mod_id: Some(name.to_owned()),
            made_for: vec!["fabric"],
            fit: Fit::Yes,
        },
        side,
    }
}

#[test]
fn a_servers_mods_change_only_while_it_is_stopped() {
    let mut screen = screen(System::Linux, with_loader(LoaderKind::Fabric, "0.16.10"));
    screen.handle(Event::Show(HOME.to_owned()));
    let reads = |round| [Effect::ReadMods(HOME.to_owned(), round)];
    assert_eq!(screen.handle(Event::OpenMods), reads(1));
    let read = |round, by_modrinth, mods| {
        Event::Mods(mods::Event::Listed {
            round,
            by_modrinth,
            mods: Ok(mods),
        })
    };
    // Modrinth knows better than the mod, also while it is asked the next time.
    screen.handle(read(
        1,
        false,
        vec![server_mod("zoom.jar", ServerSide::Yes)],
    ));
    assert_eq!(screen.mod_lines()[0].about, "May run on a server");
    screen.handle(read(1, true, vec![server_mod("zoom.jar", ServerSide::No)]));
    let about = |screen: &ServersScreen| {
        let line = screen.mod_lines().remove(0);
        (line.about, line.is_misfit, line.on)
    };
    let for_the_window = |on| ("Only for the game window".to_owned(), true, on);
    assert_eq!(about(&screen), for_the_window(true));

    let off = mods::Change::Switch {
        file: "zoom.jar".to_owned(),
        on: false,
    };
    let switch = || {
        Event::Mods(mods::Event::Switch {
            file: "zoom.jar".to_owned(),
            on: false,
        })
    };
    let changes = [Effect::ChangeMods(HOME.to_owned(), off.clone())];
    assert_eq!(screen.handle(switch()), changes);
    assert_eq!(screen.handle(switch()), [], "one at a time");
    let changed = Event::Mods(mods::Event::Changed {
        server: HOME.to_owned(),
        change: off,
        ended: Ok(None),
    });
    assert_eq!(screen.handle(changed), reads(2));
    screen.handle(read(1, true, Vec::new()));
    assert_eq!(screen.mod_lines().len(), 1, "an answer that came too late");
    let now = vec![server_mod("zoom.jar.disabled", ServerSide::Yes)];
    screen.handle(read(2, false, now));
    assert_eq!(about(&screen), for_the_window(false));

    screen.handle(Event::State(HOME.to_owned(), State::Running));
    assert_eq!(
        screen.locks_mods(),
        "Stop the server before changing its mods."
    );
    assert_eq!(screen.handle(switch()), []);
    assert_eq!(screen.handle(Event::Mods(mods::Event::Add)), []);
}

#[test]
fn a_mod_that_is_in_the_way_or_doesnt_fit_is_asked_about() {
    let mut screen = screen(System::Linux, with_loader(LoaderKind::Fabric, "0.16.10"));
    screen.handle(Event::Show(HOME.to_owned()));
    screen.handle(Event::OpenMods);
    let adds = |allow| mods::Change::Add {
        source: "wires.jar".into(),
        allow,
    };
    let asks = [Effect::AskForMod];
    assert_eq!(screen.handle(Event::Mods(mods::Event::Add)), asks);
    let picked = mods::Event::Picked(Picked::File("wires.jar".into()));
    let first = [Effect::ChangeMods(HOME.to_owned(), adds(Allow::default()))];
    assert_eq!(screen.handle(Event::Mods(picked)), first);
    let misfit = Question::Misfit {
        made_for: vec!["forge"],
        loader: Some(LoaderKind::Fabric),
    };
    screen.handle(Event::Mods(mods::Event::Changed {
        server: HOME.to_owned(),
        change: adds(Allow::default()),
        ended: Ok(Some(misfit)),
    }));
    let words =
        "This mod is made for Forge, and this server uses Fabric. It won't load. Add anyway?";
    assert_eq!(question(&screen), words);
    let anyway = Allow {
        misfit: true,
        replace: false,
    };
    let again = [Effect::ChangeMods(HOME.to_owned(), adds(anyway))];
    assert_eq!(screen.handle(Event::Yes), again);
}

/// How a server with a loader ends when its log blames a mod, or none.
fn crashed(crash: LoadCrash) -> Event {
    let ended = State::Stopped(Ended {
        reason: EndReason::Unexpected,
        exit: GameExit::Code(1),
        crash_report: None,
        last_lines: Vec::new(),
        crash: Some(crash),
    });
    Event::State(HOME.to_owned(), ended)
}

fn blames_shiny() -> LoadCrash {
    LoadCrash::Named(CrashCause {
        mod_name: "Shiny Things".to_owned(),
        file: "shiny-1.0.jar".to_owned(),
        pattern: Pattern::WrongSide,
    })
}

const SHINY: &str = "Shiny Things (shiny-1.0.jar) is made for the game window, not for a server.";

#[test]
fn a_mod_that_stopped_the_server_is_switched_off_only_when_the_player_says_so() {
    let mut screen = screen(System::Linux, known(HOME));
    screen.handle(Event::Show(HOME.to_owned()));
    screen.handle(Event::State(HOME.to_owned(), State::Starting));
    screen.handle(crashed(blames_shiny()));
    assert_eq!(problem(&screen), SHINY);
    let asked = screen.question().unwrap();
    assert_eq!(asked.text, SHINY);
    assert_eq!((&*asked.yes, asked.no), ("Switch it off", "Leave it"));
    let off = mods::Change::Switch {
        file: "shiny-1.0.jar".to_owned(),
        on: false,
    };
    // And nothing starts the server again.
    let wanted = [Effect::ChangeMods(HOME.to_owned(), off)];
    assert_eq!(screen.handle(Event::Yes), wanted);
    assert_eq!((question(&screen), problem(&screen)), Default::default());

    screen.handle(crashed(blames_shiny()));
    assert_eq!(screen.handle(Event::No), []);
    assert_eq!(question(&screen), "");
    assert_eq!(problem(&screen), SHINY, "the message stays");
}

#[test]
fn a_crash_that_names_no_mod_asks_nothing() {
    let mut screen = screen(System::Linux, known(HOME));
    screen.handle(Event::Show(HOME.to_owned()));
    screen.handle(crashed(LoadCrash::Unnamed));
    let words = "The server stopped while loading mods, and the log doesn't say which one. Its \
                 last lines are below.";
    assert_eq!(problem(&screen), words);
    assert_eq!(question(&screen), "");
}

#[test]
fn a_question_that_is_open_is_not_replaced_by_a_crash() {
    let mut screen = screen(System::Linux, known(HOME));
    screen.handle(Event::AskDelete(HOME.to_owned()));
    let before = question(&screen);
    screen.handle(crashed(blames_shiny()));
    assert_eq!(question(&screen), before);
}
