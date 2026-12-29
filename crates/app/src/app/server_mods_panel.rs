//! The mods of a server: the workers behind the panel, and what it shows.

use prism_rust_core::error::Error;
use prism_rust_core::mods::{Added, Question};
use prism_rust_core::server::ServerStore;
use slint::ComponentHandle;

use super::mods_page::updated;
use super::servers_page::failed;
use super::ui::{MainWindow, ServerModRow, ServerModsView};
use super::{App, Message, parts};
use crate::picker::Wanted;
use crate::screens::servers::mods::{Change, Event, Line};
use crate::screens::servers::{self, ServersScreen};

impl App {
    /// By what the mods say of themselves, and then by what Modrinth says too.
    pub(super) fn read_server_mods(&self, id: String, round: u32) {
        let (store, logs) = (self.server_work.store.clone(), self.paths.logs());
        let (modrinth, messages) = (self.modrinth(), self.messages.clone());
        self.runtime.spawn(async move {
            let send = |by_modrinth, mods| {
                let event = Event::Listed {
                    round,
                    by_modrinth,
                    mods,
                };
                let _ = messages.send(Message::Servers(servers::Event::Mods(event)));
            };
            let read = store.mods(&id, None).await;
            let has_some = read.as_ref().is_ok_and(|mods| !mods.is_empty());
            send(false, read.map_err(|err| failed(&err, &logs)));
            if !has_some {
                return;
            }
            let asked = async { store.mods(&id, Some(&*modrinth.await?)).await };
            match asked.await {
                Ok(mods) => send(true, Ok(mods)),
                Err(err) => {
                    let error = &err as &dyn std::error::Error;
                    tracing::warn!(error, "the mods alone say where they run");
                }
            }
        });
    }

    pub(super) fn ask_for_server_mod(&self) {
        self.with_window(|window| {
            let answer = self.picker.ask(Wanted::Mod, window.window());
            self.answer(async move { servers::Event::Mods(Event::Picked(answer.await)) });
        });
    }

    pub(super) fn change_server_mods(&self, server: String, change: Change) {
        let (store, logs) = (self.server_work.store.clone(), self.paths.logs());
        self.answer(async move {
            let ended = apply(&store, &server, &change).await;
            servers::Event::Mods(Event::Changed {
                ended: ended.map_err(|err| failed(&err, &logs)),
                server,
                change,
            })
        });
    }

    pub(super) fn connect_server_mods(&self, view: &ServerModsView<'_>) {
        let sender = || {
            let messages = self.messages.clone();
            move |event: Event| {
                let _ = messages.send(Message::Servers(servers::Event::Mods(event)));
            }
        };
        let to = sender();
        view.on_add(move || to(Event::Add));
        let to = sender();
        view.on_switch(move |file, on| {
            let file = file.into();
            to(Event::Switch { file, on });
        });
        let to = sender();
        view.on_ask_remove(move |file| to(Event::AskRemove(file.into())));
        let messages = self.messages.clone();
        view.on_leave(move || {
            let _ = messages.send(Message::Servers(servers::Event::Leave));
        });
    }
}

/// What the player has to say yes to first, if anything.
async fn apply(
    store: &ServerStore,
    server: &str,
    change: &Change,
) -> Result<Option<Question>, Error> {
    match change {
        Change::Switch { file, on } => {
            store.switch_mod(server, file, *on).await?;
        }
        Change::Remove(file) => store.remove_mod(server, file).await?,
        Change::Add { source, allow } => {
            if let Added::Ask(question) = store.add_mod(server, source, *allow).await? {
                return Ok(Some(question));
            }
        }
    }
    Ok(None)
}

pub(super) fn show_server_mods(screen: &ServersScreen, window: &MainWindow) {
    let view = window.global::<ServerModsView>();
    let server = screen.server_of_mods();
    view.set_open(server.is_some());
    let Some(server) = server else {
        return;
    };
    view.set_server(format!("{}. {}. {}.", server.name, server.note, server.status).into());
    view.set_locked(screen.locks_mods().into());
    let (words, details) = parts(screen.problem().as_ref());
    view.set_problem(words);
    view.set_details(details);
    view.set_can_change(screen.can_change_mods());
    view.set_in_their_place(screen.in_the_mods_place().into());
    let rows = screen.mod_lines().into_iter().map(ServerModRow::from);
    if let Some(rows) = updated(&view.get_rows(), rows.collect()) {
        view.set_rows(rows);
    }
}

impl From<Line> for ServerModRow {
    fn from(line: Line) -> Self {
        Self {
            sentence: line.sentence.into(),
            file: line.file.into(),
            name: line.name.into(),
            version: line.version.into(),
            about: line.about.into(),
            misfit: line.is_misfit,
            on: line.on,
        }
    }
}
