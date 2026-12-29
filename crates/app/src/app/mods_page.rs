//! The Mods page and the workers behind it.

use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use prism_rust_core::error::Error;
use prism_rust_core::installation::Installation;
use prism_rust_core::mods::{Added, ModStore, Question};
use slint::{ComponentHandle, Model as _, ModelRc, VecModel};

use super::find_page::show_find;
use super::ui::{MainWindow, ModRow, ModsView};
use super::{App, Message, parts};
use crate::messages::{self, Failure};
use crate::panics::newest_log;
use crate::picker::Wanted;
use crate::screens::MODS;
use crate::screens::mods::{Change, Effect, Event, Row};

impl App {
    pub(super) fn mods_screen(self: &Rc<Self>, event: Event) {
        let effect = self.mods.borrow_mut().handle(event);
        match effect {
            None => {}
            Some(Effect::Read(installation)) => self.read_mods(installation),
            Some(Effect::Change(installation, change)) => self.change_mods(installation, change),
            Some(Effect::PickFile) => self.with_window(|window| {
                let answer = self.picker.ask(Wanted::Mod, window.window());
                let messages = self.messages.clone();
                self.runtime.spawn(async move {
                    let _ = messages.send(Message::Mods(Event::Picked(answer.await)));
                });
            }),
            Some(Effect::OpenFolder(installation)) => {
                let failed = |failure| Message::Mods(Event::FolderNotOpened(failure));
                self.open_folder(self.mod_store.folder(&installation), failed);
            }
        }
        self.with_window(|window| {
            self.show_mods(window);
            // Play waits for a change that is on its way.
            self.show_play(window);
        });
    }

    /// The page shows the installation that is picked on Play.
    pub(super) fn mods_follow_play(self: &Rc<Self>) {
        let screen = self.screen.borrow();
        let mut mods = self.mods.borrow_mut();
        let is_news = mods.set_game_starts(screen.is_working());
        let is_another = mods.set_installation(screen.chosen());
        drop((screen, mods));
        let window = self.window.borrow();
        let is_open = window
            .as_ref()
            .is_some_and(|window| window.get_page() == MODS);
        drop(window);
        if is_another && is_open {
            self.mods_screen(Event::Open);
        } else if is_another || is_news {
            self.with_window(|window| self.show_mods(window));
        }
    }

    pub(super) fn read_mods(&self, installation: Installation) {
        let (store, logs) = (Arc::clone(&self.mod_store), self.paths.logs());
        let messages = self.messages.clone();
        self.runtime.spawn(async move {
            let listed = listed(&store, installation, &logs).await;
            let _ = messages.send(Message::Mods(listed));
        });
    }

    /// Changes the folder, then sends what is in it.
    fn change_mods(&self, installation: Installation, change: Change) {
        let (store, logs) = (Arc::clone(&self.mod_store), self.paths.logs());
        let messages = self.messages.clone();
        self.runtime.spawn(async move {
            let ended = apply(&change, &store, &installation).await.map_err(|err| {
                let error = &err as &dyn std::error::Error;
                tracing::warn!(error, "the mods weren't changed: {change:?}");
                messages::mod_failure(&err, &change.file(), &newest_log(&logs))
            });
            let id = installation.id.clone();
            if !matches!(ended, Ok(Some(_))) {
                let listed = listed(&store, installation, &logs).await;
                let _ = messages.send(Message::Mods(listed));
            }
            let _ = messages.send(Message::Mods(Event::Changed {
                installation: id,
                change,
                ended,
            }));
        });
    }

    pub(super) fn connect_mods(&self, view: &ModsView<'_>) {
        let sender = || {
            let messages = self.messages.clone();
            move |event: Event| {
                let _ = messages.send(Message::Mods(event));
            }
        };
        let to = sender();
        view.on_opened(move || to(Event::Open));
        let to = sender();
        view.on_refresh(move || to(Event::Refresh));
        let to = sender();
        view.on_add(move || to(Event::AddFromFile));
        let to = sender();
        view.on_open_folder(move || to(Event::OpenFolder));
        let to = sender();
        view.on_switch(move |file, on| {
            let file = file.into();
            to(Event::Switch { file, on });
        });
        let to = sender();
        view.on_ask_remove(move |file| to(Event::AskRemove(file.into())));
        let to = sender();
        view.on_answer(move |yes| to(if yes { Event::Yes } else { Event::No }));
    }

    pub(super) fn show_mods(&self, window: &MainWindow) {
        let screen = self.mods.borrow();
        let view = window.global::<ModsView>();
        view.set_heading(screen.heading().into());
        view.set_no_loader(screen.no_loader().into());
        view.set_has_installation(screen.has_installation());
        view.set_can_change(screen.can_change());
        view.set_can_add(screen.can_add());
        view.set_in_their_place(screen.in_their_place().into());
        view.set_at_work(screen.find().at_work().unwrap_or_default().into());
        let warnings = screen.warnings().into_iter().map(warning);
        let rows: Vec<ModRow> = warnings
            .chain(screen.rows().into_iter().map(Into::into))
            .collect();
        if let Some(rows) = updated(&view.get_rows(), rows) {
            view.set_rows(rows);
        }
        let (words, details) = parts(screen.problem());
        view.set_problem(words);
        view.set_details(details);
        // The words stay while the question goes, so it doesn't close empty.
        view.set_asks(screen.question().is_some());
        if let Some(asked) = screen.question() {
            view.set_question(asked.text.into());
            view.set_yes(asked.yes.into());
            view.set_no(asked.no.into());
            view.set_deletes(asked.deletes);
        }
        show_find(screen.find(), screen.can_install(), window);
    }
}

pub(super) async fn listed(store: &ModStore, installation: Installation, logs: &Path) -> Event {
    let mods = store.list(&installation).await.map_err(|err| {
        tracing::warn!(
            error = &err as &dyn std::error::Error,
            "no list of the mods"
        );
        Failure::new(&err, &newest_log(logs))
    });
    Event::Listed {
        installation: installation.id,
        mods,
    }
}

/// What the player has to say yes to first, if anything.
async fn apply(
    change: &Change,
    store: &ModStore,
    installation: &Installation,
) -> Result<Option<Question>, Error> {
    match change {
        Change::Switch { file, on } => {
            store.set_enabled(installation, file, *on).await?;
        }
        Change::Remove(file) => store.remove(installation, file).await?,
        Change::Add { source, allow, .. } => {
            let added = store.add_file(installation, source, *allow).await?;
            if let Added::Ask(question) = added {
                return Ok(Some(question));
            }
        }
    }
    Ok(None)
}

impl From<Row> for ModRow {
    fn from(row: Row) -> Self {
        Self {
            warning: "".into(),
            file: row.file.into(),
            name: row.name.into(),
            version: row.version.into(),
            fit: row.fit.into(),
            misfit: row.is_misfit,
            on: row.on,
        }
    }
}

fn warning(text: String) -> ModRow {
    ModRow {
        warning: text.into(),
        ..ModRow::default()
    }
}

/// Changes only the rows that differ while their number stays, so the switch that has the keyboard
/// keeps it. Otherwise a new model.
pub(super) fn updated<T: Clone + PartialEq + 'static>(
    old: &ModelRc<T>,
    new: Vec<T>,
) -> Option<ModelRc<T>> {
    if old.row_count() != new.len() {
        return Some(ModelRc::new(VecModel::from(new)));
    }
    for (place, row) in new.into_iter().enumerate() {
        if old.row_data(place).as_ref() != Some(&row) {
            old.set_row_data(place, row);
        }
    }
    None
}
