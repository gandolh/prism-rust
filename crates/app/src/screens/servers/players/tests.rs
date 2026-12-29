use prism_rust_core::server::players::{Banned, Operator};

use super::*;

const HOME: &str = "0000000a";
const STOPPED: Status = Status::Stopped;
const RUNNING: Status = Status::Running;

fn text(words: &str) -> String {
    words.to_owned()
}

fn lists() -> PlayerLists {
    let operator = |name, level| Operator {
        name: text(name),
        level,
    };
    PlayerLists {
        only_listed: true,
        whitelist: vec![text("Alex"), text("Old_Oak")],
        operators: vec![operator("Alex", 4), operator("Birch_Wood", 2)],
        banned: vec![Banned {
            name: text("old_oak"),
            reason: text("Broke the bridge"),
        }],
    }
}

fn read(lists: PlayerLists) -> Event {
    Event::Read {
        id: text(HOME),
        lists: Ok(lists),
    }
}

fn answered(order: Order, answer: Result<Response, Failure>) -> Event {
    Event::Answered {
        id: text(HOME),
        order,
        answer,
    }
}

fn told(change: Change) -> Event {
    Event::Told {
        id: text(HOME),
        changes: vec![change],
    }
}

fn panel() -> PlayersPanel {
    let mut panel = PlayersPanel::new(text(HOME));
    panel.handle(read(lists()), STOPPED).unwrap();
    panel
}

fn add(name: &str, reason: &str) -> Event {
    Event::Add {
        name: text(name),
        reason: text(reason),
    }
}

fn act(name: &str, reason: &str) -> Event {
    Event::Act {
        name: text(name),
        reason: text(reason),
    }
}

fn sends(order: Order) -> Vec<Effect> {
    vec![Effect::Order(text(HOME), order)]
}

fn rows(panel: &PlayersPanel) -> Vec<(String, String)> {
    let rows = panel.rows().into_iter();
    rows.map(|row| (row.name, row.note)).collect()
}

fn row(name: &str, note: &str) -> (String, String) {
    (text(name), text(note))
}

fn online(names: &[&str]) -> Response {
    Response::Online(Online {
        count: u32::try_from(names.len()).unwrap(),
        most: 20,
        names: names.iter().copied().map(text).collect(),
    })
}

#[test]
fn each_tab_shows_its_players_and_what_a_ban_means_for_them() {
    let mut panel = panel();
    let banned = "Banned, so this player can't join";
    assert_eq!(rows(&panel), [row("Alex", ""), row("Old_Oak", banned)]);
    panel.handle(Event::Pick(Tab::Operators), STOPPED).unwrap();
    let expected = [row("Alex", ""), row("Birch_Wood", "Operator (level 2)")];
    assert_eq!(rows(&panel), expected);
    panel
        .handle(told(Change::Opped(text("Old_Oak"))), RUNNING)
        .unwrap();
    assert_eq!(rows(&panel)[2], row("Old_Oak", banned));
    panel.handle(Event::Pick(Tab::Banned), STOPPED).unwrap();
    assert_eq!(rows(&panel), [row("old_oak", "Broke the bridge")]);

    panel.handle(Event::Pick(Tab::Online), STOPPED).unwrap();
    assert_eq!(rows(&panel), []);
    let words = "Start the server to see who is online.";
    assert_eq!(panel.in_their_place(STOPPED), words);
    assert!(!panel.can_change(STOPPED));
}

#[test]
fn a_name_or_a_reason_that_breaks_the_rules_is_refused_before_anything_is_sent() {
    let mut panel = panel();
    for name in ["ab", "Seventeen_Letters", "a b", "a\nb", "Steve\n", ""] {
        assert_eq!(panel.handle(add(name, ""), STOPPED).unwrap(), []);
        let words = "Names are 3 to 16 letters, digits or underscores.";
        assert_eq!(panel.note(), words, "{name:?}");
    }
    assert!(panel.can_change(STOPPED));
    // A blank beside the name was no part of it.
    let sent = panel.handle(add(" Steve_1 ", ""), STOPPED).unwrap();
    assert_eq!(sent, sends(Order::AddToWhitelist(text("Steve_1"))));
    assert_eq!(panel.note(), "");

    let mut panel = self::panel();
    panel.handle(Event::Pick(Tab::Banned), RUNNING).unwrap();
    assert_eq!(panel.handle(add("Steve", "a\nb"), RUNNING).unwrap(), []);
    let words = "A reason is one line of at most 200 characters.";
    assert_eq!(panel.note(), words);
    let sent = panel.handle(add("Steve", " Lunch "), RUNNING).unwrap();
    let ban = Order::Ban {
        name: text("Steve"),
        reason: text("Lunch"),
    };
    assert_eq!(sent, sends(ban));
}

#[test]
fn each_button_sends_its_order_and_one_is_carried_out_at_a_time() {
    let name = || text("Alex");
    for (tab, order) in [
        (Tab::Whitelist, Order::RemoveFromWhitelist(name())),
        (Tab::Operators, Order::RemoveOperator(name())),
        (Tab::Banned, Order::Pardon(name())),
        (
            Tab::Online,
            Order::Kick {
                name: name(),
                reason: text("Lunch"),
            },
        ),
    ] {
        let mut panel = panel();
        panel.handle(Event::Pick(tab), RUNNING).unwrap();
        let sent = panel.handle(act("Alex", "Lunch"), RUNNING).unwrap();
        assert_eq!(sent, sends(order.clone()), "{tab:?}");
        assert!(!panel.can_change(RUNNING));
        assert_eq!(panel.handle(act("Alex", ""), RUNNING).unwrap(), []);
        let words = Response::Unchanged(text("No player was found"));
        panel.handle(answered(order, Ok(words)), RUNNING).unwrap();
        assert_eq!(panel.note(), "No player was found");
        assert!(panel.can_change(RUNNING));
    }

    let mut panel = panel();
    panel.handle(Event::Pick(Tab::Operators), STOPPED).unwrap();
    let sent = panel.handle(add("Alex_2", ""), STOPPED).unwrap();
    assert_eq!(sent, sends(Order::MakeOperator(text("Alex_2"))));
    let mut panel = self::panel();
    let sent = panel.handle(Event::OnlyListed(false), STOPPED).unwrap();
    assert_eq!(sent, sends(Order::OnlyListed(false)));
    // The switch waits for the answer.
    assert!(panel.only_listed());
    let done = Ok(Response::Changed(Change::OnlyListed(false)));
    panel
        .handle(answered(Order::OnlyListed(false), done), STOPPED)
        .unwrap();
    assert!(!panel.only_listed());
}

#[test]
fn a_server_that_starts_or_stops_locks_the_panel() {
    for (status, words) in [
        (Status::Starting, "Wait for the server to finish starting."),
        (Status::Stopping, "Wait for the server to stop."),
        (Status::Running, ""),
        (Status::Stopped, ""),
    ] {
        let mut panel = panel();
        assert_eq!(locks_players(status), words);
        assert_eq!(panel.can_change(status), words.is_empty());
        let sent = panel.handle(add("Steve", ""), status).unwrap();
        assert_eq!(sent.is_empty(), !words.is_empty(), "{status:?}");
    }
}

#[test]
fn a_change_the_server_confirms_is_on_the_list_also_when_it_comes_late() {
    let mut panel = panel();
    let order = Order::AddToWhitelist(text("steve"));
    let done = Ok(Response::Changed(Change::Whitelisted(text("Steve"))));
    panel.handle(add("steve", ""), RUNNING).unwrap();
    let event = answered(order.clone(), done);
    assert!(event.uses_up_what_is_typed());
    panel.handle(event, RUNNING).unwrap();
    panel
        .handle(told(Change::Whitelisted(text("Steve"))), RUNNING)
        .unwrap();
    assert_eq!(rows(&panel)[2..], [row("Steve", "")]);

    // Not in time, but then it does.
    panel.handle(add("Slow", ""), RUNNING).unwrap();
    let silent = Err(Failure::plain(NO_CONFIRMATION));
    let event = answered(Order::AddToWhitelist(text("Slow")), silent);
    assert!(!event.uses_up_what_is_typed());
    panel.handle(event, RUNNING).unwrap();
    let words = "The server didn't confirm. Check the console.";
    assert_eq!(panel.note(), words);
    panel
        .handle(told(Change::Whitelisted(text("Slow"))), RUNNING)
        .unwrap();
    assert_eq!(panel.note(), "");
    assert_eq!(rows(&panel)[3..], [row("Slow", "")]);

    // Of an earlier run, whose console can still be read. The files know better now.
    panel
        .handle(told(Change::Whitelisted(text("Gone"))), STOPPED)
        .unwrap();
    assert_eq!(rows(&panel).len(), 4);
}

#[test]
fn what_the_server_says_before_the_lists_are_read_isnt_lost() {
    let mut panel = PlayersPanel::new(text(HOME));
    assert_eq!(panel.in_their_place(RUNNING), "Loading...");
    assert!(!panel.can_change(RUNNING));
    panel
        .handle(told(Change::Whitelisted(text("Steve"))), RUNNING)
        .unwrap();
    panel.handle(read(PlayerLists::default()), RUNNING).unwrap();
    assert_eq!(rows(&panel), [row("Steve", "")]);
    // Another server's, asked for by a page that is gone.
    let other = Event::Read {
        id: text("0000000b"),
        lists: Ok(lists()),
    };
    panel.handle(other, RUNNING).unwrap();
    assert_eq!(rows(&panel), [row("Steve", "")]);
}

#[test]
fn who_is_online_is_asked_when_it_is_looked_at_and_when_the_server_is_ready() {
    let ask = || sends(Order::WhoIsOnline);
    let mut panel = panel();
    let pick = || Event::Pick(Tab::Online);
    assert_eq!(panel.handle(pick(), STOPPED).unwrap(), []);
    assert_eq!(panel.server_is(Status::Starting), []);
    assert_eq!(panel.server_is(RUNNING), ask());
    assert_eq!(panel.in_their_place(RUNNING), "Loading...");
    let event = answered(Order::WhoIsOnline, Ok(online(&[])));
    panel.handle(event, RUNNING).unwrap();
    assert_eq!(panel.in_their_place(RUNNING), "Nobody is online.");
    assert_eq!(panel.counted(), "0 of 20 players online.");

    // Refresh.
    assert_eq!(panel.handle(add("", ""), RUNNING).unwrap(), ask());
    let event = answered(Order::WhoIsOnline, Ok(online(&["Steve", "Alex"])));
    panel.handle(event, RUNNING).unwrap();
    assert_eq!(rows(&panel), [row("Steve", ""), row("Alex", "")]);
    assert_eq!(panel.in_their_place(RUNNING), "");

    // One who is kicked is gone, but not for the console's older lines.
    panel
        .handle(told(Change::Kicked(text("Alex"))), RUNNING)
        .unwrap();
    assert_eq!(rows(&panel).len(), 2);
    let kick = Order::Kick {
        name: text("Steve"),
        reason: String::new(),
    };
    panel.handle(act("Steve", ""), RUNNING).unwrap();
    let done = Ok(Response::Changed(Change::Kicked(text("Steve"))));
    panel.handle(answered(kick, done), RUNNING).unwrap();
    assert_eq!(rows(&panel), [row("Alex", "")]);
    assert_eq!(panel.counted(), "1 of 20 players online.");

    // The server's end: its files are read again, and nobody is on it.
    let again = vec![Effect::ReadPlayers(text(HOME))];
    assert_eq!(panel.server_is(STOPPED), again);
    assert_eq!(rows(&panel), []);
    assert_eq!(panel.counted(), "");
    // Another tab asks nothing.
    panel.handle(Event::Pick(Tab::Banned), RUNNING).unwrap();
    assert_eq!(panel.server_is(RUNNING), []);
}

#[test]
fn a_failure_with_details_goes_to_the_page_and_an_empty_list_says_so() {
    let mut panel = panel();
    let failure = Failure {
        words: text("Can't look the name up right now."),
        details: text("503"),
    };
    panel.handle(add("Steve", ""), STOPPED).unwrap();
    let order = Order::AddToWhitelist(text("Steve"));
    let event = answered(order, Err(failure.clone()));
    assert_eq!(panel.handle(event, STOPPED).unwrap_err(), failure);
    assert_eq!(panel.note(), "");
    assert!(panel.can_change(STOPPED));

    panel.handle(read(PlayerLists::default()), STOPPED).unwrap();
    for (tab, words) in [
        (
            Tab::Whitelist,
            "Nobody is on the whitelist yet. Add a friend by name.",
        ),
        (Tab::Operators, "This server has no operators yet."),
        (Tab::Banned, "Nobody is banned."),
    ] {
        panel.handle(Event::Pick(tab), STOPPED).unwrap();
        assert_eq!(panel.in_their_place(STOPPED), words);
    }
}
