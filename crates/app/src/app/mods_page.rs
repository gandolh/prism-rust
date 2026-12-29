//! The Mods page and the workers behind it.

use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use prism_rust_core::error::{Error, ErrorKind};
use prism_rust_core::installation::Installation;
use prism_rust_core::modplatform::modrinth::{ModUpdater, Update};
use prism_rust_core::mods::{Added, ModStore, Question};
use prism_rust_core::net::download::DownloadOptions;
use slint::{ComponentHandle, Model as _, ModelRc, VecModel};
use tokio::runtime::Handle;
use tokio_util::sync::CancellationToken;

use super::find_page::{failed, show_find};
use super::ui::{MainWindow, ModRow, ModsView};
use super::{App, Message, parts};
use crate::job::follow;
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
                let not_opened = |failure| Message::Mods(Event::FolderNotOpened(failure));
                self.open_folder(self.mod_store.folder(&installation), not_opened);
            }
            Some(Effect::Check(installation)) => self.check_for_updates(installation),
            Some(Effect::Update(installation, updates)) => self.update_mods(installation, updates),
            Some(Effect::CancelUpdate) => {
                if let Some(job) = &*self.update_job.borrow() {
                    job.cancel();
                }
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

    fn updater(&self) -> impl Future<Output = Result<ModUpdater, Error>> + Send + 'static {
        let (installer, store) = (self.installer(), Arc::clone(&self.mod_store));
        async move { Ok(ModUpdater::new(installer.await?, store)) }
    }

    fn check_for_updates(&self, installation: Installation) {
        let (updater, logs) = (self.updater(), self.paths.logs());
        let messages = self.messages.clone();
        self.runtime.spawn(async move {
            let checked = async { updater.await?.check(&installation).await };
            let checked = checked.await.map_err(|err| failed(&err, &logs));
            let _ = messages.send(Message::Mods(Event::Checked {
                installation: installation.id,
                checked,
            }));
        });
    }

    /// Updates, then sends what is in the folder, then how it ended.
    fn update_mods(&self, installation: Installation, updates: Vec<Update>) {
        let stop = CancellationToken::new();
        self.update_job.replace(Some(stop.clone()));
        let downloads = self.settings.borrow().settings().concurrent_downloads;
        let options = DownloadOptions::new(&self.paths, downloads);
        let (updater, store) = (self.updater(), Arc::clone(&self.mod_store));
        let (messages, logs) = (self.messages.clone(), self.paths.logs());
        self.runtime.spawn(async move {
            let id = installation.id.clone();
            let show = |progress| {
                let _ = messages.send(Message::Mods(Event::Updating(progress)));
            };
            let work = async {
                let (updater, own) = (updater.await?, installation.clone());
                let job = updater.apply(own, updates, options, &Handle::current());
                // Cancel may have been pressed before there was a job to cancel.
                let cancel = job.cancel.clone();
                let passes_it_on = tokio::spawn(async move {
                    stop.cancelled().await;
                    cancel.cancel();
                });
                let ended = follow(job, show, |_| {}).await;
                passes_it_on.abort();
                ended
            };
            let (files, (said, problem)) = match work.await {
                Ok(done) => {
                    let words = messages::updated(&done, &newest_log(&logs));
                    let files = done.updated.into_iter().map(|one| one.old);
                    (files.collect(), words)
                }
                Err(err) if err.kind() == ErrorKind::Cancelled => Default::default(),
                Err(err) => (Vec::new(), (String::new(), Some(failed(&err, &logs)))),
            };
            let listed = listed(&store, installation, &logs).await;
            let _ = messages.send(Message::Mods(listed));
            let _ = messages.send(Message::Mods(Event::Updated {
                installation: id,
                files,
                said,
                problem,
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
        view.on_check(move || to(Event::CheckForUpdates));
        let to = sender();
        view.on_ask_update(move |file| to(Event::AskUpdate(file.into())));
        let to = sender();
        view.on_ask_update_all(move || to(Event::AskUpdateAll));
        let to = sender();
        view.on_cancel_update(move || to(Event::CancelUpdate));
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
        let updates = screen.updates();
        view.set_has_updates_line(screen.has_updates_line());
        view.set_about_updates(updates.line().into());
        view.set_updates(updates.found().len().try_into().unwrap_or(i32::MAX));
        view.set_updating(updates.is_busy());
        view.set_can_check(screen.can_check());
        view.set_can_update(screen.can_update());
        view.set_can_cancel(updates.can_cancel());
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
            has_update: row.has_update,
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
