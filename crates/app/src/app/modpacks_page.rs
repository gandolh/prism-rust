//! The view that adds a modpack, and the workers behind it.

use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use prism_rust_core::error::{Error, ErrorKind};
use prism_rust_core::loader::support;
use prism_rust_core::modplatform::modrinth::{Kind, PackInstaller, Search};
use prism_rust_core::net::download::DownloadOptions;
use prism_rust_core::task::{JobHandle, Progress};
use slint::{ComponentHandle, Model as _, ModelRc, TimerMode, VecModel};
use tokio::runtime::Handle;
use tokio_util::sync::CancellationToken;

use super::mods_page::updated;
use super::ui::{Choice, MainWindow, ModpacksView, OptionalFile, PackRow};
use super::{App, Message, changed, parts, place};
use crate::job::follow;
use crate::messages::{self, Failure};
use crate::panics::newest_log;
use crate::picker::Wanted;
use crate::screens::modpacks::{Effect, Event, Page, Row, State};

/// A search is sent when nothing was typed for this long.
const PAUSE: Duration = Duration::from_millis(300);

impl App {
    pub(super) fn modpacks_screen(self: &Rc<Self>, event: Event) {
        let opens = event == Event::Open;
        let effect = self.modpacks.borrow_mut().handle(event);
        if let Some(effect) = effect {
            self.carry_out_modpacks(effect);
        }
        self.with_window(|window| {
            if opens {
                // Only then does the field not know better.
                window.global::<ModpacksView>().set_text("".into());
            }
            self.show_modpacks(window);
            // Play waits for an install.
            self.show_play(window);
        });
    }

    fn carry_out_modpacks(&self, effect: Effect) {
        match effect {
            Effect::WaitForMore => {
                let messages = self.messages.clone();
                self.typing.start(TimerMode::SingleShot, PAUSE, move || {
                    let _ = messages.send(Message::Modpacks(Event::StoppedTyping));
                });
            }
            Effect::Search(page) => {
                let search = search_for(&page);
                let modrinth = self.modrinth();
                let found = async move { modrinth.await?.search(&search).await };
                self.look_up(found, |found| Event::Found { page, found });
            }
            Effect::ListVersions { project, game } => {
                let installer = self.pack_installer();
                let (id, own) = (project.clone(), game.clone());
                let versions = async move {
                    let installer = installer.await?;
                    installer.versions(&id, own.as_deref()).await
                };
                self.look_up(versions, |versions| Event::Versions {
                    project,
                    game,
                    versions,
                });
            }
            Effect::AskForFile => self.with_window(|window| {
                let answer = self.picker.ask(Wanted::Modpack, window.window());
                let messages = self.messages.clone();
                self.runtime.spawn(async move {
                    let _ = messages.send(Message::Modpacks(Event::Picked(answer.await)));
                });
            }),
            Effect::Fetch {
                project,
                version,
                game,
            } => {
                let (installer, options) = (self.pack_installer(), self.pack_options());
                let job = async move {
                    let installer = installer.await?;
                    let version = match version {
                        Some(version) => version,
                        None => {
                            let versions = installer.versions(&project, game.as_deref()).await?;
                            let first = versions.into_iter().next();
                            first.ok_or_else(|| {
                                Error::new(ErrorKind::Unsupported, messages::NO_PACK_VERSION)
                            })?
                        }
                    };
                    Ok(installer.fetch(version, options, &Handle::current()))
                };
                let ended = self.pack_job(job);
                self.report(async move { Event::Read(ended.await) });
            }
            Effect::ReadFile(file) => {
                let installer = self.pack_installer();
                self.look_up(async move { installer.await?.open(file).await }, |read| {
                    Event::Read(read.map(Some))
                });
            }
            Effect::Install(pack, choices) => {
                let (installer, options) = (self.pack_installer(), self.pack_options());
                let job = async move {
                    let installer = installer.await?;
                    Ok(installer.install(pack, choices, options, &Handle::current()))
                };
                let ended = self.pack_job(job);
                let (store, logs) = (Arc::clone(&self.store), self.paths.logs());
                let messages = self.messages.clone();
                self.report(async move {
                    let ended = ended.await;
                    if let Ok(Some(made)) = &ended {
                        let entries = store.list().await.map_err(|err| failed(&err, &logs));
                        let made = Some(made.id.clone());
                        let _ = messages.send(Message::Stored { entries, made });
                    }
                    Event::Ended(ended)
                });
            }
            Effect::Discard(pack) => {
                self.runtime.spawn_blocking(move || drop(pack));
            }
            Effect::CancelJob => {
                if let Some(job) = &*self.pack_job.borrow() {
                    job.cancel();
                }
            }
        }
    }

    fn report(&self, event: impl Future<Output = Event> + Send + 'static) {
        let messages = self.messages.clone();
        self.runtime.spawn(async move {
            let _ = messages.send(Message::Modpacks(event.await));
        });
    }

    /// Does the work on a worker, and sends what came of it.
    fn look_up<T: Send + 'static>(
        &self,
        work: impl Future<Output = Result<T, Error>> + Send + 'static,
        event: impl FnOnce(Result<T, Failure>) -> Event + Send + 'static,
    ) {
        let logs = self.paths.logs();
        self.report(async move { event(work.await.map_err(|err| failed(&err, &logs))) });
    }

    /// Follows the job that `start` makes to its end, and sends how far it is. `None` when it was
    /// cancelled, which can come before there is a job.
    fn pack_job<T: Send + 'static>(
        &self,
        start: impl Future<Output = Result<JobHandle<T>, Error>> + Send + 'static,
    ) -> impl Future<Output = Result<Option<T>, Failure>> + Send + 'static {
        let stop = CancellationToken::new();
        self.pack_job.replace(Some(stop.clone()));
        let (messages, logs) = (self.messages.clone(), self.paths.logs());
        async move {
            let show = |progress: Progress| {
                let _ = messages.send(Message::Modpacks(Event::Progress(progress)));
            };
            let Some(started) = stop.run_until_cancelled(start).await else {
                return Ok(None);
            };
            let job = started.map_err(|err| failed(&err, &logs))?;
            let cancel = job.cancel.clone();
            let passes_it_on = tokio::spawn(async move {
                stop.cancelled().await;
                cancel.cancel();
            });
            let ended = follow(job, show, |_| {}).await;
            passes_it_on.abort();
            match ended {
                Ok(done) => Ok(Some(done)),
                Err(err) if err.kind() == ErrorKind::Cancelled => Ok(None),
                Err(err) => Err(failed(&err, &logs)),
            }
        }
    }

    fn pack_options(&self) -> DownloadOptions {
        let downloads = self.settings.borrow().settings().concurrent_downloads;
        DownloadOptions::new(&self.paths, downloads)
    }

    fn pack_installer(
        &self,
    ) -> impl Future<Output = Result<Arc<PackInstaller>, Error>> + Send + 'static {
        let modrinth = self.modrinth();
        let (store, paths) = (Arc::clone(&self.store), self.paths.clone());
        async move {
            let installer = PackInstaller::new(modrinth.await?, store, &paths, support);
            Ok(Arc::new(installer))
        }
    }

    pub(super) fn connect_modpacks(&self, view: &ModpacksView<'_>) {
        let sender = || {
            let messages = self.messages.clone();
            move |event: Event| {
                let _ = messages.send(Message::Modpacks(event));
            }
        };
        let to = sender();
        view.on_open(move || to(Event::Open));
        let to = sender();
        view.on_back(move || to(Event::Back));
        let to = sender();
        view.on_open_file(move || to(Event::OpenFile));
        let to = sender();
        view.on_type(move |text| to(Event::Type(text.into())));
        let to = sender();
        view.on_pick_game(move |game| to(Event::PickGame(game.into())));
        let to = sender();
        view.on_retry(move || to(Event::Retry));
        let to = sender();
        view.on_more(move || to(Event::More));
        let to = sender();
        view.on_pick_version(move |project, choice| {
            let (project, choice) = (project.into(), choice.into());
            to(Event::PickVersion { project, choice });
        });
        let to = sender();
        view.on_install(move |project| to(Event::Install(project.into())));
        let to = sender();
        view.on_cancel(move || to(Event::Cancel));
        let to = sender();
        view.on_tick(move |path, on| {
            let path = path.into();
            to(Event::Tick { path, on });
        });
        let to = sender();
        view.on_answer(move |yes| to(if yes { Event::Yes } else { Event::No }));
    }

    pub(super) fn show_modpacks(&self, window: &MainWindow) {
        let screen = self.modpacks.borrow();
        let view = window.global::<ModpacksView>();
        view.set_can_install(screen.can_install());
        view.set_can_cancel(screen.can_cancel());
        view.set_at_work(screen.at_work().unwrap_or_default().into());
        let (words, details) = parts(screen.problem());
        view.set_problem(words);
        view.set_details(details);
        view.set_note(screen.note().into());

        view.set_shown(screen.is_open());
        if screen.is_open() {
            let games = screen.games();
            let chosen = games.iter().position(|row| row.id == screen.game());
            let text = chosen.map_or("", |place| &games[place].text);
            view.set_game_text(text.into());
            view.set_game_chosen(place(chosen));
            if let Some(games) = changed(&view.get_games(), games.into_iter().map(Choice::from)) {
                view.set_games(games);
            }
            view.set_searching(screen.is_searching());
            view.set_searched_for(screen.searched_for().into());
            view.set_in_their_place(screen.in_their_place().into());
            let old = view.get_rows();
            let rows = screen.rows().into_iter().enumerate();
            let mut rows: Vec<PackRow> = rows.map(|(at, row)| drawn(row, at, &old)).collect();
            if screen.has_more() {
                rows.push(PackRow {
                    more: true,
                    ..PackRow::default()
                });
            }
            if let Some(rows) = updated(&old, rows) {
                view.set_rows(rows);
            }
            let (words, details) = parts(screen.lost());
            view.set_lost(words);
            view.set_lost_details(details);
        }

        // The words stay while a question goes, so it doesn't close empty.
        let optional = screen.optional();
        let question = screen.question();
        view.set_can_agree(screen.can_agree());
        if let Some((text, files)) = &optional {
            view.set_choose_text(text.into());
            let files = files.iter().map(|file| OptionalFile {
                path: (&file.path).into(),
                text: (&file.text).into(),
                on: file.on,
            });
            if let Some(files) = updated(&view.get_optional(), files.collect()) {
                view.set_optional(files);
            }
        }
        if let Some(question) = &question {
            view.set_question(question.into());
        }
        view.set_asks(question.is_some());
        view.set_chooses(optional.is_some());
    }
}

fn search_for(page: &Page) -> Search {
    Search {
        kind: Kind::Modpack,
        text: page.text.clone(),
        game: page.game.clone(),
        loaders: Vec::new(),
        offset: page.offset,
    }
}

fn failed(err: &Error, logs: &Path) -> Failure {
    tracing::warn!(error = err as &dyn std::error::Error, "a modpack");
    messages::modrinth_failure(err, &newest_log(logs))
}

/// With the list of versions that the page has, when that says the same: a new one would close it.
fn drawn(row: Row, at: usize, old: &ModelRc<PackRow>) -> PackRow {
    let choices = row.versions.into_iter().map(Choice::from);
    let old = old.row_data(at).filter(|old| *old.id == *row.id);
    let versions = match old {
        Some(old) => changed(&old.versions, choices).unwrap_or(old.versions),
        None => ModelRc::new(VecModel::from(choices.collect::<Vec<_>>())),
    };
    PackRow {
        more: false,
        id: row.id.into(),
        title: row.title.into(),
        about: row.about.into(),
        description: row.description.into(),
        failed: row.state == State::Failed,
        at_work: row.state == State::AtWork,
        version: row.version.into(),
        versions,
        chosen: place(Some(row.chosen)),
    }
}
