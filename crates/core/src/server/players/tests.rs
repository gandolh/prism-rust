use std::path::PathBuf;

use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::build_info::user_agent;
use crate::endpoints::Endpoints;
use crate::net::client::ClientOptions;
use crate::paths::DataPaths;
use crate::server::{NewServer, Server};

const ALEX: &str = "36532b5e-c442-3dbb-a24c-c7e55d0f979a";
const NOTCH: &str = "069a79f4-44e9-4726-a5be-fca90e38aaf5";
const NAME_RULE: &str = "Names are 3 to 16 letters, digits or underscores.";

/// A server that has run once, with every request answered by a server of this test.
struct Desk {
    _dir: tempfile::TempDir,
    store: ServerStore,
    server: Server,
    profiles: Profiles,
    mojang: MockServer,
    client: Client,
}

impl Desk {
    /// As the server left its files, with keys that no version of it writes.
    async fn new() -> Self {
        let desk = Self::without_files().await;
        for (name, text) in [
            (
                "whitelist.json",
                include_str!("../../../tests/fixtures/server/whitelist.json"),
            ),
            (
                "ops.json",
                include_str!("../../../tests/fixtures/server/ops.json"),
            ),
            (
                "banned-players.json",
                include_str!("../../../tests/fixtures/server/banned-players.json"),
            ),
            (
                "banned-ips.json",
                "[ {\"ip\":\"192.0.2.7\",\"reason\":\"x\"} ]",
            ),
        ] {
            desk.write(name, text);
        }
        desk.write(
            "server.properties",
            "motd=Friends\nwhite-list=true\nonline-mode=true\n",
        );
        desk
    }

    /// Its first start is still to come.
    async fn without_files() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let paths = DataPaths::current(Some(dir.path().to_owned())).unwrap();
        let store = ServerStore::new(&paths);
        let new = Server::new(NewServer {
            name: "Friends".to_owned(),
            minecraft: "1.21.1".to_owned(),
            loader: None,
            memory_mb: None,
            port: 25565,
            operator: None,
        });
        let server = store.create(new.unwrap(), |_, _| async { Ok(()) }).await;
        let mojang = MockServer::start().await;
        let endpoints = Endpoints::mock(&mojang.uri()).unwrap();
        Self {
            _dir: dir,
            server: server.unwrap(),
            profiles: Profiles::new(&paths),
            store,
            client: Client::new(endpoints, &user_agent(None), ClientOptions::default()).unwrap(),
            mojang,
        }
    }

    fn folder(&self) -> PathBuf {
        self.store.folder(&self.server.id)
    }

    fn write(&self, name: &str, text: &str) {
        fs::write(self.folder().join(name), text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.folder().join(name)).unwrap()
    }

    fn json(&self, name: &str) -> Value {
        serde_json::from_str(&self.read(name)).unwrap()
    }

    /// Everything in the folder, to see that nothing of it changed.
    fn files(&self) -> Vec<(String, String)> {
        let mut files: Vec<_> = fs::read_dir(self.folder())
            .unwrap()
            .map(|file| file.unwrap().file_name().into_string().unwrap())
            .map(|name| (name.clone(), self.read(&name)))
            .collect();
        files.sort();
        files
    }

    async fn mojang_knows(&self, name: &str, times: u64, response: ResponseTemplate) {
        let place = "/api.minecraftservices.com/minecraft/profile/lookup/name";
        Mock::given(method("GET"))
            .and(path(format!("{place}/{name}")))
            .respond_with(response)
            .expect(times)
            .mount(&self.mojang)
            .await;
    }

    async fn asked(&self) -> usize {
        self.mojang.received_requests().await.unwrap().len()
    }

    async fn lists(&self) -> PlayerLists {
        self.store.players(&self.server.id).await.unwrap()
    }

    async fn order(&self, order: Order) -> Result<Response, Error> {
        let id = &self.server.id;
        carry_out(id, order, &self.store, &self.profiles, &self.client).await
    }

    async fn refused(&self, order: Order) -> String {
        let refused = self.order(order).await.unwrap_err();
        assert_eq!(refused.kind(), ErrorKind::Invalid);
        refused.sentence().to_owned()
    }
}

fn notch() -> ResponseTemplate {
    let answer = include_str!("../../../tests/fixtures/server/profile.json");
    ResponseTemplate::new(200).set_body_string(answer)
}

fn text(words: &str) -> String {
    words.to_owned()
}

fn changed(change: Change) -> Response {
    Response::Changed(change)
}

fn unchanged(words: &str) -> Response {
    Response::Unchanged(text(words))
}

fn online(count: u32, names: &[&str]) -> Response {
    Response::Online(Online {
        count,
        most: 20,
        names: names.iter().copied().map(text).collect(),
    })
}

fn banned(name: &str, reason: &str) -> Change {
    Change::Banned {
        name: text(name),
        reason: text(reason),
    }
}

/// Every order that has a name, with this one.
fn orders_about(name: &str) -> [Order; 7] {
    let (name, reason) = (text(name), String::new);
    [
        Order::AddToWhitelist(name.clone()),
        Order::RemoveFromWhitelist(name.clone()),
        Order::MakeOperator(name.clone()),
        Order::RemoveOperator(name.clone()),
        Order::Pardon(name.clone()),
        Order::Ban {
            name: name.clone(),
            reason: reason(),
        },
        Order::Kick {
            name,
            reason: reason(),
        },
    ]
}

#[tokio::test]
async fn the_files_of_a_server_are_read_and_missing_ones_are_empty_lists() {
    let desk = Desk::new().await;
    let expected = PlayerLists {
        only_listed: true,
        whitelist: vec![text("Alex"), text("Birch_Wood")],
        operators: vec![
            Operator {
                name: text("Birch_Wood"),
                level: 2,
            },
            Operator {
                name: text("Alex"),
                level: 4,
            },
        ],
        banned: vec![Banned {
            name: text("Old_Oak"),
            reason: text("Broke the bridge"),
        }],
    };
    let lists = desk.lists().await;
    assert_eq!(lists, expected);
    assert!(lists.is_banned("old_oak"));
    assert!(!lists.is_banned("Alex"));

    let new = Desk::without_files().await;
    assert_eq!(new.lists().await, PlayerLists::default());

    // A list that can't be read is never taken for an empty one, which a change would write.
    desk.write("ops.json", "[{\"name\": ");
    let refused = desk.store.players(&desk.server.id).await.unwrap_err();
    let words = "This server's ops.json is damaged. Repair or delete it in the server's folder.";
    assert_eq!(refused.sentence(), words);
    let words_again = desk.refused(Order::RemoveOperator(text("Alex"))).await;
    assert_eq!(words_again, words);
    assert_eq!(desk.read("ops.json"), "[{\"name\": ");
}

#[tokio::test]
async fn a_name_or_a_reason_that_breaks_the_rules_changes_and_asks_nothing() {
    let desk = Desk::new().await;
    let before = desk.files();
    for name in [
        "ab",
        "Seventeen_Letters",
        "a b",
        "a\nb",
        "Steve\r",
        "Steve\nstop",
        "",
    ] {
        for order in orders_about(name) {
            assert_eq!(desk.refused(order).await, NAME_RULE, "{name:?}");
        }
    }
    for reason in ["Bye\nstop", "Bye\rstop", "Bye\n", &"x".repeat(201)] {
        let order = Order::Ban {
            name: text("Alex"),
            reason: text(reason),
        };
        let words = "A reason is one line of at most 200 characters.";
        assert_eq!(desk.refused(order).await, words, "{reason:?}");
    }
    assert_eq!(desk.files(), before);
    assert_eq!(desk.asked().await, 0);
}

#[tokio::test]
async fn a_stopped_servers_whitelist_keeps_everything_else_in_it() {
    let desk = Desk::new().await;
    desk.mojang_knows("notch", 1, notch()).await;
    let ips = desk.read("banned-ips.json");
    let added = desk.order(Order::AddToWhitelist(text("notch"))).await;
    let expected = changed(Change::Whitelisted(text("Notch")));
    assert_eq!(added.unwrap(), expected);
    let alex = json!({"uuid": ALEX, "name": "Alex", "addedBy": "a tool of the player's own"});
    let birch = json!({"uuid": "0f0e0d0c-0b0a-4908-8706-050403020100", "name": "Birch_Wood"});
    let new = json!({"uuid": NOTCH, "name": "Notch"});
    assert_eq!(desk.json("whitelist.json"), json!([alex, birch, new]));

    // Whatever its capitals, and without another request.
    let again = desk.order(Order::AddToWhitelist(text("NOTCH"))).await;
    let expected = unchanged("Notch is already on the whitelist.");
    assert_eq!(again.unwrap(), expected);

    let gone = desk.order(Order::RemoveFromWhitelist(text("birch_wood")));
    let expected = changed(Change::Unwhitelisted(text("Birch_Wood")));
    assert_eq!(gone.await.unwrap(), expected);
    assert_eq!(desk.json("whitelist.json"), json!([alex, new]));
    let gone = desk.order(Order::RemoveFromWhitelist(text("Birch_Wood")));
    let expected = unchanged("Birch_Wood isn't on the whitelist.");
    assert_eq!(gone.await.unwrap(), expected);

    // Nothing is left beside the files, and the others are as they were.
    let names: Vec<String> = desk.files().into_iter().map(|(name, _)| name).collect();
    let expected = [
        "banned-ips.json",
        "banned-players.json",
        "ops.json",
        "server.properties",
        "server.toml",
        "whitelist.json",
    ];
    assert_eq!(names, expected);
    assert_eq!(desk.read("banned-ips.json"), ips);
    assert!(desk.lists().await.only_listed);
}

/// Mojang knows the player under a newer name than the list does.
#[tokio::test]
async fn a_player_with_another_name_now_isnt_added_twice() {
    let desk = Desk::new().await;
    let listed = format!("[{{\"uuid\":\"{NOTCH}\",\"name\":\"Older_Name\"}}]");
    desk.write("whitelist.json", &listed);
    desk.mojang_knows("Notch", 1, notch()).await;
    let added = desk.order(Order::AddToWhitelist(text("Notch"))).await;
    let expected = unchanged("Notch is already on the whitelist.");
    assert_eq!(added.unwrap(), expected);
    assert_eq!(desk.read("whitelist.json"), listed);
}

#[tokio::test]
async fn an_operator_gets_level_four_and_an_older_level_is_never_raised() {
    let desk = Desk::new().await;
    desk.mojang_knows("Notch", 1, notch()).await;
    let made = desk.order(Order::MakeOperator(text("Notch"))).await;
    assert_eq!(made.unwrap(), changed(Change::Opped(text("Notch"))));
    let operators = desk.json("ops.json");
    let new = json!({"uuid": NOTCH, "name": "Notch", "level": 4, "bypassesPlayerLimit": false});
    assert_eq!(operators[2], new);
    assert_eq!(operators[0]["since"]["day"], 3);

    let made = desk.order(Order::MakeOperator(text("birch_wood"))).await;
    let expected = unchanged("Birch_Wood is already an operator.");
    assert_eq!(made.unwrap(), expected);
    assert_eq!(desk.json("ops.json")[0]["level"], 2);
    let gone = desk.order(Order::RemoveOperator(text("Birch_Wood"))).await;
    assert_eq!(gone.unwrap(), changed(Change::Deopped(text("Birch_Wood"))));
    let gone = desk.order(Order::RemoveOperator(text("Birch_Wood"))).await;
    let expected = unchanged("Birch_Wood isn't an operator.");
    assert_eq!(gone.unwrap(), expected);
    let names: Vec<String> = desk
        .lists()
        .await
        .operators
        .into_iter()
        .map(|operator| operator.name)
        .collect();
    assert_eq!(names, ["Alex", "Notch"]);
}

#[tokio::test]
async fn a_ban_is_written_as_the_server_writes_one_and_pardoned() {
    let desk = Desk::new().await;
    // A server that checks no accounts: the id comes from the name, and nobody is asked.
    desk.write("server.properties", "online-mode=false\n");
    let steve = "5627dd98-e6be-3c21-b8a8-e92344183641";
    for (reason, written) in [("", "Banned by an operator."), ("Broke: a \"bridge\"", "")] {
        let written = if written.is_empty() { reason } else { written };
        let order = Order::Ban {
            name: text("Steve"),
            reason: text(reason),
        };
        let expected = changed(banned("Steve", written));
        assert_eq!(desk.order(order.clone()).await.unwrap(), expected);
        let mut new = desk.json("banned-players.json")[1].take();
        let created = new.as_object_mut().unwrap().remove("created").unwrap();
        let shape: String = created
            .as_str()
            .unwrap()
            .chars()
            .map(|letter| if letter.is_ascii_digit() { '0' } else { letter })
            .collect();
        assert_eq!(shape, "0000-00-00 00:00:00 +0000");
        let expected = json!({
            "uuid": steve, "name": "Steve", "source": "Server", "expires": "forever",
            "reason": written,
        });
        assert_eq!(new, expected);
        let expected = unchanged("Steve is already banned.");
        assert_eq!(desk.order(order).await.unwrap(), expected);
        let pardoned = desk.order(Order::Pardon(text("steve"))).await;
        assert_eq!(pardoned.unwrap(), changed(Change::Pardoned(text("Steve"))));
        let pardoned = desk.order(Order::Pardon(text("steve"))).await;
        assert_eq!(pardoned.unwrap(), unchanged("steve isn't banned."));
    }
    assert_eq!(desk.json("banned-players.json")[0]["case"], 17);
    assert_eq!(desk.asked().await, 0);
}

#[test]
fn a_time_is_written_as_a_server_writes_it() {
    for (seconds, written) in [
        (0, "1970-01-01 00:00:00 +0000"),
        (951_782_400 + 86_399, "2000-02-29 23:59:59 +0000"),
        (1_798_761_600 - 1, "2026-12-31 23:59:59 +0000"),
        (1_798_761_600, "2027-01-01 00:00:00 +0000"),
    ] {
        let time = UNIX_EPOCH + Duration::from_secs(seconds);
        assert_eq!(server_time(time), written);
    }
}

#[tokio::test]
async fn a_name_that_isnt_found_writes_nothing() {
    let desk = Desk::new().await;
    let before = desk.files();
    desk.mojang_knows("Nobody_7", 1, ResponseTemplate::new(404))
        .await;
    let words = desk.refused(Order::MakeOperator(text("Nobody_7"))).await;
    assert_eq!(words, "No player named Nobody_7 exists.");
    desk.mojang_knows("Steve", 1, ResponseTemplate::new(429))
        .await;
    let words = desk.refused(Order::AddToWhitelist(text("Steve"))).await;
    assert!(words.starts_with("Can't look the name up"), "{words}");
    assert_eq!(desk.files(), before);
}

#[tokio::test]
async fn a_stopped_servers_door_is_a_setting_and_nobody_is_on_it() {
    let desk = Desk::new().await;
    let opened = desk.order(Order::OnlyListed(false)).await;
    assert_eq!(opened.unwrap(), changed(Change::OnlyListed(false)));
    let expected = "motd=Friends\nwhite-list=false\nonline-mode=true\n";
    assert_eq!(desk.read("server.properties"), expected);
    assert!(!desk.lists().await.only_listed);

    let kick = Order::Kick {
        name: text("Alex"),
        reason: String::new(),
    };
    for order in [kick, Order::WhoIsOnline] {
        let words = "The server isn't running, so nobody is on it.";
        assert_eq!(desk.refused(order).await, words);
    }
}

#[test]
fn every_answer_of_a_console_is_read() {
    let fixture = include_str!("../../../tests/fixtures/server/console.txt");
    let known = fixture.lines().filter(|line| !line.starts_with('#'));
    let read: Vec<(&str, Option<Response>)> = known
        .map(|line| {
            let (command, line) = line.split_once(" => ").unwrap();
            (command, parse_response(line))
        })
        .collect();
    let steve = || text("Steve");
    let expected = [
        (
            "whitelist add Steve",
            Some(changed(Change::Whitelisted(steve()))),
        ),
        (
            "whitelist remove Steve",
            Some(changed(Change::Unwhitelisted(steve()))),
        ),
        ("whitelist on", Some(changed(Change::OnlyListed(true)))),
        ("whitelist off", Some(changed(Change::OnlyListed(false)))),
        // The launcher sends none of the ones without an answer.
        ("whitelist reload", None),
        ("whitelist list", None),
        ("whitelist list", None),
        ("op Steve", Some(changed(Change::Opped(steve())))),
        ("deop Steve", Some(changed(Change::Deopped(steve())))),
        (
            "ban Steve",
            Some(changed(banned("Steve", "Banned by an operator."))),
        ),
        (
            "ban Steve Broke the bridge: twice",
            Some(changed(banned("Steve", "Broke the bridge: twice"))),
        ),
        ("pardon Steve", Some(changed(Change::Pardoned(steve())))),
        ("ban-ip 192.0.2.7", None),
        ("pardon-ip 192.0.2.7", None),
        ("kick Steve", Some(changed(Change::Kicked(steve())))),
        ("kick Steve Lunch", Some(changed(Change::Kicked(steve())))),
        ("list", Some(online(0, &[]))),
        ("list", Some(online(1, &["Steve"]))),
        ("list", Some(online(2, &["Steve", "Alex"]))),
        ("stop", None),
    ];
    assert_eq!(read, expected);
}

#[test]
fn a_refusal_is_the_servers_own_line_and_older_words_are_known() {
    let read = |words: &str| parse_response(&format!("[12:00:00] [Server thread/INFO]: {words}"));
    for words in [
        "Nothing changed. The player is already banned",
        "Player is already whitelisted",
        "Player is not whitelisted",
        "That player does not exist",
        "No player was found",
        "Whitelist is already turned on",
    ] {
        assert_eq!(read(words), Some(unchanged(words)));
    }
    let steve = || text("Steve");
    for (words, change) in [
        ("Opped Steve", Change::Opped(steve())),
        ("De-opped Steve", Change::Deopped(steve())),
        ("Banned player Steve", banned("Steve", "")),
        ("Unbanned player Steve", Change::Pardoned(steve())),
        ("Kicked Steve from the game", Change::Kicked(steve())),
        ("Turned on the whitelist", Change::OnlyListed(true)),
        // 1.13's, with one word less.
        ("Banned player: Again", banned("player", "Again")),
    ] {
        assert_eq!(read(words), Some(changed(change)), "{words}");
    }
    let older = read("There are 1 of a max 20 players online: Steve");
    assert_eq!(older, Some(online(1, &["Steve"])));

    // Said by a player, or nothing of ours.
    for words in [
        "<Alex> Added Steve to the whitelist",
        "<Alex> x]: Banned Steve: for good",
        "* Alex Nothing changed.",
        "Steve joined the game",
        "Added a b to the whitelist",
        "Banned IP",
        "",
    ] {
        assert_eq!(read(words), None, "{words}");
    }
}

#[test]
fn what_the_server_says_changes_the_lists_once() {
    let mut lists = PlayerLists::default();
    let steve = || text("Steve");
    for change in [
        Change::Whitelisted(steve()),
        Change::Whitelisted(steve()),
        Change::Opped(steve()),
        Change::Opped(steve()),
        banned("Steve", "Lunch"),
        banned("Steve", "Supper"),
        Change::OnlyListed(true),
        Change::Kicked(steve()),
    ] {
        lists.apply(&change);
    }
    let expected = PlayerLists {
        only_listed: true,
        whitelist: vec![steve()],
        operators: vec![Operator {
            name: steve(),
            level: 4,
        }],
        banned: vec![Banned {
            name: steve(),
            reason: text("Supper"),
        }],
    };
    assert_eq!(lists, expected);
    for change in [
        Change::Unwhitelisted(text("steve")),
        Change::Deopped(text("STEVE")),
        Change::Pardoned(steve()),
        Change::OnlyListed(false),
    ] {
        lists.apply(&change);
    }
    assert_eq!(lists, PlayerLists::default());
}

/// A script stands in for the server.
#[cfg(unix)]
mod running {
    use std::sync::mpsc;

    use tokio::time::{advance, pause, resume};

    use super::*;
    use crate::server::{ServerCommand, spawn};

    /// Prints what it reads, then what 26.4.1 would answer.
    const TALKING: &str = r#"
        say() { echo "[12:00:02] [Server thread/INFO]: $*"; }
        [ -e wait ] && read -r go
        say 'Done (0.5s)! For help, type "help"'
        while read -r line; do
            echo "> $line"
            set -- $line
            case "$line" in
            "whitelist add Slow") read -r go; say "Added Slow to the whitelist" ;;
            "whitelist add Birch_Wood") say "Player is already whitelisted" ;;
            "whitelist add "*)
                say "Added Alex to the whitelist"
                say "Added Steve to the whitelist" ;;
            "whitelist remove "*) say "Removed Steve from the whitelist" ;;
            "whitelist on") say "Whitelist is now turned on" ;;
            "whitelist off") say "Whitelist is now turned off" ;;
            "op "*) say "Made Steve a server operator" ;;
            "deop "*) say "Made Steve no longer a server operator" ;;
            "ban "*) shift 2; say "Banned Steve: ${*:-Banned by an operator.}" ;;
            "pardon "*) say "Unbanned Steve" ;;
            "kick "*) shift 2; say "Kicked Steve: ${*:-Kicked by an operator.}" ;;
            list) say "There are 2 of a max of 20 players online: Steve, Alex" ;;
            stop) exit 0 ;;
            esac
        done
        exit 7"#;

    impl Desk {
        fn start(&self) -> RunningServer {
            let command = ServerCommand {
                program: PathBuf::from("/bin/sh"),
                args: vec![text("-c"), text(TALKING)],
                cwd: self.folder(),
            };
            spawn(&command, &self.server, &self.store).unwrap()
        }

        async fn start_ready(&self) -> RunningServer {
            let server = self.start();
            let mut state = server.state();
            state
                .wait_for(|state| *state == State::Running)
                .await
                .unwrap();
            server
        }
    }

    /// What was typed to it.
    fn typed(server: &RunningServer) -> Vec<String> {
        let lines = server.console().since(0).0;
        let typed = lines.iter().filter_map(|line| line.strip_prefix("> "));
        typed.map(text).collect()
    }

    async fn end(server: &RunningServer) {
        server.stop();
        server.wait().await;
    }

    #[tokio::test]
    async fn a_running_server_is_told_by_its_console_and_its_files_stay_as_they_are() {
        let desk = Desk::new().await;
        let before = desk.files();
        let server = desk.start_ready().await;
        let steve = || text("Steve");
        let ban = |reason| Order::Ban {
            name: steve(),
            reason: text(reason),
        };
        let kick = Order::Kick {
            name: steve(),
            reason: text("Lunch is ready"),
        };
        for (order, command, response) in [
            (
                Order::AddToWhitelist(text("steve")),
                "whitelist add steve",
                changed(Change::Whitelisted(steve())),
            ),
            (
                Order::AddToWhitelist(text("Birch_Wood")),
                "whitelist add Birch_Wood",
                unchanged("Player is already whitelisted"),
            ),
            (
                Order::RemoveFromWhitelist(steve()),
                "whitelist remove Steve",
                changed(Change::Unwhitelisted(steve())),
            ),
            (
                Order::OnlyListed(true),
                "whitelist on",
                changed(Change::OnlyListed(true)),
            ),
            (
                Order::OnlyListed(false),
                "whitelist off",
                changed(Change::OnlyListed(false)),
            ),
            (
                Order::MakeOperator(steve()),
                "op Steve",
                changed(Change::Opped(steve())),
            ),
            (
                Order::RemoveOperator(steve()),
                "deop Steve",
                changed(Change::Deopped(steve())),
            ),
            (
                ban(""),
                "ban Steve",
                changed(banned("Steve", "Banned by an operator.")),
            ),
            (
                ban("Broke the bridge"),
                "ban Steve Broke the bridge",
                changed(banned("Steve", "Broke the bridge")),
            ),
            (
                Order::Pardon(steve()),
                "pardon Steve",
                changed(Change::Pardoned(steve())),
            ),
            (
                kick,
                "kick Steve Lunch is ready",
                changed(Change::Kicked(steve())),
            ),
            (Order::WhoIsOnline, "list", online(2, &["Steve", "Alex"])),
        ] {
            assert_eq!(desk.order(order).await.unwrap(), response, "{command}");
            let last = typed(&server).pop();
            assert_eq!(last.as_deref(), Some(command));
        }
        assert_eq!(desk.files(), before);
        assert_eq!(desk.asked().await, 0, "the server looks names up itself");
        end(&server).await;
    }

    #[tokio::test]
    async fn no_line_break_reaches_the_console() {
        let desk = Desk::new().await;
        let server = desk.start_ready().await;
        for end in ["\nop Alex", "\rop Alex", "\n", "\r"] {
            for order in orders_about(&format!("Steve{end}")) {
                assert_eq!(desk.refused(order).await, NAME_RULE);
            }
            let (name, reason) = (text("Steve"), format!("Bye{end}"));
            let ban = Order::Ban {
                name: name.clone(),
                reason: reason.clone(),
            };
            for order in [ban, Order::Kick { name, reason }] {
                assert_eq!(desk.refused(order).await, BAD_REASON);
            }
        }
        // What comes last is all there is.
        desk.order(Order::WhoIsOnline).await.unwrap();
        assert_eq!(typed(&server), ["list"]);
        end(&server).await;
    }

    /// The test's clock moves only by hand.
    #[tokio::test]
    async fn a_server_that_says_nothing_for_three_seconds_didnt_confirm() {
        let desk = Desk::new().await;
        let server = desk.start_ready().await;
        let (release, held) = mpsc::channel::<()>();
        tokio::task::spawn_blocking(move || held.recv());
        pause();
        let order = desk.order(Order::AddToWhitelist(text("Slow")));
        let mut order = std::pin::pin!(order);
        let is_typed = async {
            while typed(&server).is_empty() {
                server.console().more_than(1).await;
            }
            advance(Duration::from_millis(2_900)).await;
        };
        tokio::select! {
            early = &mut order => panic!("after less than 3 seconds: {early:?}"),
            () = is_typed => {}
        }
        advance(Duration::from_millis(200)).await;
        let refused = order.await.unwrap_err();
        assert_eq!(
            refused.sentence(),
            "The server didn't confirm. Check the console."
        );
        drop(release);
        resume();
        end(&server).await;
    }

    #[tokio::test]
    async fn a_server_that_starts_or_stops_is_told_nothing() {
        let desk = Desk::new().await;
        desk.write("wait", "");
        let server = desk.start();
        let words = desk.refused(Order::AddToWhitelist(text("Steve"))).await;
        assert_eq!(words, "Wait for the server to finish starting.");
        server.send("go").unwrap();
        let mut state = server.state();
        state
            .wait_for(|state| *state == State::Running)
            .await
            .unwrap();
        // It waits for a line before it goes on, so it can't stop yet.
        server.send("whitelist add Slow").unwrap();
        server.stop();
        state
            .wait_for(|state| *state == State::Stopping)
            .await
            .unwrap();
        let words = desk.refused(Order::AddToWhitelist(text("Steve"))).await;
        assert_eq!(words, "Wait for the server to stop.");
        // The first one was the line it waited for.
        server.send("stop").unwrap();
        server.wait().await;
        assert!(!desk.read("whitelist.json").contains("Steve"));
        assert_eq!(typed(&server), ["whitelist add Slow", "stop"]);
    }
}
