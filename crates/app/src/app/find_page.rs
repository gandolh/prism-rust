//! The view that finds mods, and the workers behind it.

use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use prism_rust_core::error::{Error, ErrorKind};
use prism_rust_core::installation::Installation;
use prism_rust_core::modplatform::modrinth::{InstallPlan, Kind, Search};
use prism_rust_core::mods::accepted_loaders;
use prism_rust_core::net::download::DownloadOptions;
use slint::{ComponentHandle, Model as _, ModelRc, TimerMode, VecModel};
use tokio::runtime::Handle;
use tokio_util::sync::CancellationToken;

use super::mods_page::{listed, updated};
use super::ui::{Choice, FindRow, FindView, MainWindow};
use super::{App, Message, changed, parts, place};
use crate::job::follow;
use crate::messages::{self, Failure};
use crate::panics::newest_log;
use crate::screens::mods::find::{Effect, Event, FindScreen, Page, Row, State};

/// A search is sent when nothing was typed for this long.
const PAUSE: Duration = Duration::from_millis(300);

impl App {
    pub(super) fn find_screen(self: &Rc<Self>, event: Event) {
        let opens = event == Event::Open;
        let effects = self.mods.borrow_mut().handle_find(event);
        for effect in effects {
            self.carry_out_find(effect);
        }
        self.with_window(|window| {
            if opens {
                // Only then does the field not know better.
                window.global::<FindView>().set_text("".into());
            }
            self.show_mods(window);
            // Play waits for an install.
            self.show_play(window);
        });
    }

    fn carry_out_find(&self, effect: Effect) {
        match effect {
            Effect::WaitForMore => {
                let messages = self.messages.clone();
                self.typing.start(TimerMode::SingleShot, PAUSE, move || {
                    let _ = messages.send(Message::FindMods(Event::StoppedTyping));
                });
            }
            Effect::Search(installation, page) => {
                let search = search_for(&installation, &page);
                let installer = self.installer();
                let found = async move { installer.await?.modrinth().search(&search).await };
                self.find_out(found, |found| Event::Found { page, found });
            }
            Effect::LookUp(installation) => {
                let id = installation.id.clone();
                let installer = self.installer();
                let known = async move { installer.await?.installed(&installation).await };
                self.find_out(known, |known| {
                    // Without an answer a mod that is there is offered, and the plan says that it is.
                    let known = known.unwrap_or_default().into_iter();
                    Event::Known {
                        installation: id,
                        projects: known.map(|one| one.version.project_id).collect(),
                    }
                });
            }
            Effect::ListVersions(installation, project) => {
                let (installer, id) = (self.installer(), project.clone());
                let versions = async move {
                    let installer = installer.await?;
                    installer.fitting_versions(&installation, &id).await
                };
                self.find_out(versions, |versions| Event::Versions { project, versions });
            }
            Effect::Plan {
                installation,
                project,
                version,
            } => {
                let (installer, id) = (self.installer(), project.clone());
                let plan = async move {
                    let installer = installer.await?;
                    let plan = installer.plan_install(&installation, &id, version.as_deref());
                    plan.await
                };
                self.find_out(plan, |plan| Event::Planned { project, plan });
            }
            Effect::Run(plan) => self.install(plan),
            Effect::CancelInstall => {
                if let Some(job) = &*self.install_job.borrow() {
                    job.cancel();
                }
            }
            Effect::ReadFolder(installation) => self.read_mods(installation),
        }
    }

    /// Does the work on a worker, and sends what came of it.
    fn find_out<T: Send + 'static>(
        &self,
        work: impl Future<Output = Result<T, Error>> + Send + 'static,
        event: impl FnOnce(Result<T, Failure>) -> Event + Send + 'static,
    ) {
        let (messages, logs) = (self.messages.clone(), self.paths.logs());
        self.runtime.spawn(async move {
            let found = work.await.map_err(|err| failed(&err, &logs));
            let _ = messages.send(Message::FindMods(event(found)));
        });
    }

    /// Installs, then sends what is in the folder, then how it ended.
    fn install(&self, plan: InstallPlan) {
        let stop = CancellationToken::new();
        self.install_job.replace(Some(stop.clone()));
        let downloads = self.settings.borrow().settings().concurrent_downloads;
        let options = DownloadOptions::new(&self.paths, downloads);
        let (installer, store) = (self.installer(), self.mod_store.clone());
        let (messages, logs) = (self.messages.clone(), self.paths.logs());
        self.runtime.spawn(async move {
            let installation = plan.installation.clone();
            let show = |progress| {
                let _ = messages.send(Message::FindMods(Event::Progress(progress)));
            };
            let work = async {
                let job = installer
                    .await?
                    .run_install(plan, options, &Handle::current());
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
            let ended = match work.await {
                Ok(done) => Ok(Some(done)),
                Err(err) if err.kind() == ErrorKind::Cancelled => Ok(None),
                Err(err) => Err(failed(&err, &logs)),
            };
            let listed = listed(&store, installation, &logs).await;
            let _ = messages.send(Message::Mods(listed));
            let _ = messages.send(Message::FindMods(Event::Ended(ended)));
        });
    }

    pub(super) fn connect_find(&self, view: &FindView<'_>) {
        let sender = || {
            let messages = self.messages.clone();
            move |event: Event| {
                let _ = messages.send(Message::FindMods(event));
            }
        };
        let to = sender();
        view.on_open(move || to(Event::Open));
        let to = sender();
        view.on_back(move || to(Event::Back));
        let to = sender();
        view.on_type(move |text| to(Event::Type(text.into())));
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
        view.on_answer(move |yes| to(if yes { Event::Yes } else { Event::No }));
    }
}

fn search_for(installation: &Installation, page: &Page) -> Search {
    Search {
        kind: Kind::Mod,
        text: page.text.clone(),
        game: Some(installation.minecraft().to_owned()),
        loaders: accepted_loaders(installation).to_vec(),
        offset: page.offset,
    }
}

pub(super) fn failed(err: &Error, logs: &Path) -> Failure {
    tracing::warn!(error = err as &dyn std::error::Error, "Modrinth");
    messages::modrinth_failure(err, &newest_log(logs))
}

pub(super) fn show_find(screen: &FindScreen, can_change: bool, window: &MainWindow) {
    let view = window.global::<FindView>();
    view.set_shown(screen.is_open());
    if screen.is_open() {
        view.set_heading(screen.heading().into());
        view.set_can_search(screen.can_search());
        view.set_searching(screen.is_searching());
        view.set_searched_for(screen.searched_for().into());
        view.set_in_their_place(screen.in_their_place().into());
        view.set_can_install(can_change && screen.can_install());
        view.set_can_cancel(screen.can_cancel());
        let old = view.get_rows();
        let rows = screen.rows().into_iter().enumerate();
        let mut rows: Vec<FindRow> = rows.map(|(place, row)| drawn(row, place, &old)).collect();
        if screen.has_more() {
            rows.push(FindRow {
                more: true,
                ..FindRow::default()
            });
        }
        if let Some(rows) = updated(&old, rows) {
            view.set_rows(rows);
        }
        let (words, details) = parts(screen.lost());
        view.set_lost(words);
        view.set_lost_details(details);
        let (words, details) = parts(screen.problem());
        view.set_problem(words);
        view.set_details(details);
        view.set_notes(screen.notes().into());
    }
    // The words stay while the question goes, so it doesn't close empty.
    let question = screen.question();
    view.set_asks(question.is_some());
    view.set_can_agree(can_change);
    if let Some(question) = question {
        view.set_question(question.into());
    }
}

/// With the list of versions that the page has, when that says the same: a new one would close it.
fn drawn(row: Row, at: usize, old: &ModelRc<FindRow>) -> FindRow {
    let choices = row.versions.into_iter().map(Choice::from);
    let old = old.row_data(at).filter(|old| *old.id == *row.id);
    let versions = match old {
        Some(old) => changed(&old.versions, choices).unwrap_or(old.versions),
        None => ModelRc::new(VecModel::from(choices.collect::<Vec<_>>())),
    };
    FindRow {
        more: false,
        id: row.id.into(),
        title: row.title.into(),
        about: row.about.into(),
        description: row.description.into(),
        failed: row.state == State::Failed,
        at_work: row.state == State::AtWork,
        installed: row.state == State::Installed,
        version: row.version.into(),
        versions,
        chosen: place(row.chosen),
    }
}
