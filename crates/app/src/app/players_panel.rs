//! The Players panel of a server, and what it asks of core.

use prism_rust_core::server::players::{Order, Response, carry_out, parse_response};
use slint::ComponentHandle;

use super::mods_page::updated;
use super::servers_page::failed;
use super::ui::{MainWindow, PlayerRow, PlayersView};
use super::{App, Message, parts};
use crate::messages::LOADING;
use crate::screens::servers::players::{self, Event, Tab, locks_players};
use crate::screens::servers::{self, ServersScreen};

impl App {
    pub(super) fn read_players(&self, id: String) {
        let (store, logs) = (self.server_work.store.clone(), self.paths.logs());
        self.answer(async move {
            let lists = store.players(&id).await;
            let lists = lists.map_err(|err| failed(&err, &logs));
            servers::Event::Players(Event::Read { id, lists })
        });
    }

    pub(super) fn order_players(&self, id: String, order: Order) {
        let work = &self.server_work;
        let (store, profiles) = (work.store.clone(), work.profiles.clone());
        let (client, logs) = (self.client(), self.paths.logs());
        self.answer(async move {
            let done =
                async { carry_out(&id, order.clone(), &store, &profiles, &client.await?).await };
            let answer = done.await.map_err(|err| failed(&err, &logs));
            servers::Event::Players(Event::Answered { id, order, answer })
        });
    }

    /// Looks through a server's new lines for what they say of its players.
    pub(super) fn tell_players(&self, id: &str, lines: &[String]) {
        let said = lines.iter().filter_map(|line| parse_response(line));
        let changes: Vec<_> = said
            .filter_map(|response| match response {
                Response::Changed(change) => Some(change),
                Response::Online(_) | Response::Unchanged(_) => None,
            })
            .collect();
        if !changes.is_empty() {
            let id = id.to_owned();
            let event = servers::Event::Players(Event::Told { id, changes });
            let _ = self.messages.send(Message::Servers(event));
        }
    }

    pub(super) fn connect_players(&self, view: &PlayersView<'_>) {
        let sender = || {
            let messages = self.messages.clone();
            move |event: Event| {
                let _ = messages.send(Message::Servers(servers::Event::Players(event)));
            }
        };
        let to = sender();
        view.on_pick(move |index| {
            let index = usize::try_from(index).unwrap_or_default();
            to(Event::Pick(Tab::ALL[index.min(Tab::ALL.len() - 1)]));
        });
        let to = sender();
        view.on_add(move |name, reason| {
            let (name, reason) = (name.into(), reason.into());
            to(Event::Add { name, reason });
        });
        let to = sender();
        view.on_act(move |name, reason| {
            let (name, reason) = (name.into(), reason.into());
            to(Event::Act { name, reason });
        });
        let to = sender();
        view.on_turn(move |on| to(Event::OnlyListed(on)));
        let messages = self.messages.clone();
        view.on_leave(move || {
            let _ = messages.send(Message::Servers(servers::Event::Leave));
        });
    }
}

/// What the player typed is dealt with.
pub(super) fn empty_fields(window: &MainWindow) {
    let view = window.global::<PlayersView>();
    view.set_name("".into());
    view.set_reason("".into());
}

pub(super) fn show_players(screen: &ServersScreen, window: &MainWindow) {
    let view = window.global::<PlayersView>();
    let shown = screen.players();
    view.set_open(shown.is_some());
    let Some((panel, server, status)) = shown else {
        return;
    };
    let tab = panel.tab();
    let place = Tab::ALL.iter().position(|one| *one == tab);
    view.set_tab(super::place(place));
    view.set_server(format!("{}. {}.", server.name, server.status).into());
    view.set_locked(locks_players(status).into());
    let problem = screen.problem();
    let (words, details) = parts(problem.as_ref());
    view.set_problem(words);
    view.set_details(details);
    view.set_can_change(panel.can_change(status));
    view.set_only_listed(panel.only_listed());
    view.set_add_label(tab.add_label().into());
    view.set_row_label(tab.row_label().into());
    view.set_note(panel.note().into());
    view.set_counted(panel.counted().into());
    let in_their_place = match panel.in_their_place(status) {
        // They won't come: the problem says why.
        LOADING if problem.is_some() => "",
        words => words,
    };
    view.set_in_their_place(in_their_place.into());
    let rows = panel.rows().into_iter().map(PlayerRow::from).collect();
    if let Some(rows) = updated(&view.get_rows(), rows) {
        view.set_rows(rows);
    }
}

impl From<players::PlayerRow> for PlayerRow {
    fn from(row: players::PlayerRow) -> Self {
        Self {
            name: row.name.into(),
            note: row.note.into(),
        }
    }
}
