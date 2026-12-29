//! The other view of the Mods screen: finding mods on Modrinth, and installing one. One install runs
//! at a time, and it goes on while another page or another installation is shown.

use std::collections::{HashMap, HashSet};

use prism_rust_core::installation::Installation;
use prism_rust_core::modplatform::made_for;
use prism_rust_core::modplatform::modrinth::{
    Hit, InstallPlan, Installed, Kept, SearchPage, Version, VersionType, newest,
};
use prism_rust_core::mods::accepted_loaders;
use prism_rust_core::task::Progress;

use crate::messages::{self, Failure};
use crate::screens::Choice;

/// The row of a mod's versions that asks for the others. No version has such an id.
const OTHERS: &str = "other versions";

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    // From the page. A mod is named by its project's id.
    Open,
    Back,
    Type(String),
    /// Nothing was typed for a moment.
    StoppedTyping,
    Retry,
    More,
    PickVersion {
        project: String,
        choice: String,
    },
    Install(String),
    Cancel,
    // From the question.
    Yes,
    No,
    // From the workers.
    Found {
        page: Page,
        found: Result<SearchPage, Failure>,
    },
    /// The projects that are in the mods folder of the installation with this id.
    Known {
        installation: String,
        projects: HashSet<String>,
    },
    Versions {
        project: String,
        versions: Result<Vec<Version>, Failure>,
    },
    Planned {
        project: String,
        plan: Result<InstallPlan, Failure>,
    },
    Progress(Progress),
    /// `None` when it was cancelled. The new list of files came before this.
    Ended(Result<Option<Installed>, Failure>),
}

/// What the caller has to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Say [`Event::StoppedTyping`] when a moment has passed since the last one of these.
    WaitForMore,
    Search(Installation, Page),
    /// Find out which mods of the installation Modrinth knows.
    LookUp(Installation),
    ListVersions(Installation, String),
    Plan {
        installation: Installation,
        project: String,
        /// `None` for the newest.
        version: Option<String>,
    },
    Run(InstallPlan),
    CancelInstall,
    /// Read the folder, for the list that is shown again.
    ReadFolder(Installation),
}

/// One page of the results for a text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Page {
    pub text: String,
    /// How many results come before it.
    pub offset: u64,
}

#[derive(Default)]
pub struct FindScreen {
    /// `None` while the list of the installation's own mods is shown.
    view: Option<View>,
    at_work: Option<AtWork>,
}

struct View {
    installation: Installation,
    /// As it is in the field.
    text: String,
    /// What was asked for last. An answer to anything else comes too late.
    asked: Page,
    is_searching: bool,
    /// `None` until something was found or not found.
    hits: Option<Vec<Hit>>,
    total: u64,
    /// Why there is no answer.
    lost: Option<Failure>,
    known: HashSet<String>,
    versions: HashMap<String, Versions>,
    /// The mods whose install failed.
    failed: HashSet<String>,
    /// Why the last one did.
    problem: Option<Failure>,
    kept: Vec<Kept>,
}

enum Versions {
    Loading,
    Listed {
        /// The newest first.
        versions: Vec<Version>,
        /// Its place in them.
        chosen: usize,
    },
}

struct AtWork {
    installation: String,
    project: String,
    step: Step,
}

enum Step {
    Planning,
    Asking(InstallPlan),
    Running {
        title: String,
        /// Everything that is installed once it is done.
        projects: Vec<String>,
        progress: Progress,
        is_cancelled: bool,
    },
}

/// A result as the page shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub title: String,
    /// Under the title: who made it, or what is being done with it.
    pub about: String,
    pub description: String,
    pub state: State,
    pub version: String,
    pub versions: Vec<Choice>,
    /// The place of `version` in `versions`.
    pub chosen: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Offered,
    /// Its install failed, and it is offered again.
    Failed,
    AtWork,
    Installed,
}

impl FindScreen {
    /// `can_change` is no while a game starts.
    pub fn handle(
        &mut self,
        event: Event,
        installation: Option<&Installation>,
        can_change: bool,
    ) -> Vec<Effect> {
        match event {
            Event::Open => return self.open(installation),
            Event::Back => {
                let view = self.view.take();
                self.stop_asking();
                return view
                    .map(|view| Effect::ReadFolder(view.installation))
                    .into_iter()
                    .collect();
            }
            Event::Cancel => return self.cancel(),
            Event::No => self.stop_asking(),
            Event::Yes if can_change => return self.agree().into_iter().collect(),
            Event::Install(project) if can_change && self.at_work.is_none() => {
                return self.plan(project).into_iter().collect();
            }
            Event::Planned { project, plan } => self.take_plan(&project, plan),
            Event::Progress(news) => {
                if let Some(Step::Running { progress, .. }) = self.step() {
                    *progress = news;
                }
            }
            Event::Ended(ended) => self.end(ended),
            Event::Yes | Event::Install(_) => {}
            other => {
                let effect = self.view.as_mut().and_then(|view| view.handle(other));
                return effect.into_iter().collect();
            }
        }
        Vec::new()
    }

    fn open(&mut self, installation: Option<&Installation>) -> Vec<Effect> {
        let Some(installation) = installation.cloned() else {
            return Vec::new();
        };
        let mut view = View::new(installation.clone());
        let effects = if view.has_loader() {
            vec![view.search(0), Effect::LookUp(installation)]
        } else {
            Vec::new()
        };
        self.view = Some(view);
        effects
    }

    /// The installation on Play is another one now. An install that runs goes on.
    pub fn leave(&mut self) {
        self.view = None;
        self.stop_asking();
    }

    fn step(&mut self) -> Option<&mut Step> {
        self.at_work.as_mut().map(|work| &mut work.step)
    }

    fn stop_asking(&mut self) {
        if !self.is_busy() {
            self.at_work = None;
        }
    }

    fn cancel(&mut self) -> Vec<Effect> {
        if let Some(Step::Running { is_cancelled, .. }) = self.step() {
            *is_cancelled = true;
            return vec![Effect::CancelInstall];
        }
        self.at_work = None;
        Vec::new()
    }

    fn plan(&mut self, project: String) -> Option<Effect> {
        let view = self.view.as_mut()?;
        view.failed.remove(&project);
        view.problem = None;
        view.kept.clear();
        let version = match view.versions.get(&project) {
            Some(Versions::Listed { versions, chosen }) => {
                versions.get(*chosen).map(|version| version.id.clone())
            }
            _ => None,
        };
        let installation = view.installation.clone();
        self.at_work = Some(AtWork {
            installation: installation.id.clone(),
            project: project.clone(),
            step: Step::Planning,
        });
        Some(Effect::Plan {
            installation,
            project,
            version,
        })
    }

    /// Unless the player gave up on it by now.
    fn take_plan(&mut self, project: &str, plan: Result<InstallPlan, Failure>) {
        let waits =
            |work: &&mut AtWork| work.project == project && matches!(work.step, Step::Planning);
        let Some(work) = self.at_work.as_mut().filter(waits) else {
            return;
        };
        match plan {
            // It came into the folder some other way.
            Ok(plan) if plan.add.is_empty() && plan.switch_on.is_empty() => {
                self.at_work = None;
                if let Some(view) = &mut self.view {
                    view.known.insert(project.to_owned());
                }
            }
            Ok(plan) => work.step = Step::Asking(plan),
            Err(failure) => {
                self.at_work = None;
                self.fail(project.to_owned(), failure);
            }
        }
    }

    fn agree(&mut self) -> Option<Effect> {
        let step = self.step()?;
        let Step::Asking(plan) = step else {
            return None;
        };
        let plan = plan.clone();
        let projects = plan.add.iter().map(|one| one.version.project_id.clone());
        *step = Step::Running {
            title: plan.title.clone(),
            projects: projects.collect(),
            progress: Progress::default(),
            is_cancelled: false,
        };
        Some(Effect::Run(plan))
    }

    fn end(&mut self, ended: Result<Option<Installed>, Failure>) {
        let Some(work) = self.at_work.take() else {
            return;
        };
        let view = self.view.as_mut();
        let view = view.filter(|view| view.installation.id == work.installation);
        match (ended, view) {
            (Ok(Some(done)), Some(view)) => {
                view.known.insert(work.project);
                if let Step::Running { projects, .. } = work.step {
                    view.known.extend(projects);
                }
                view.kept = done.kept;
            }
            (Err(failure), Some(_)) => self.fail(work.project, failure),
            _ => {}
        }
    }

    fn fail(&mut self, project: String, failure: Failure) {
        if let Some(view) = &mut self.view {
            view.failed.insert(project);
            view.problem = Some(failure);
        }
    }

    pub fn is_open(&self) -> bool {
        self.view.is_some()
    }

    /// Whether files are on their way into a mods folder.
    pub fn is_busy(&self) -> bool {
        let step = self.at_work.as_ref().map(|work| &work.step);
        matches!(step, Some(Step::Running { .. }))
    }

    /// What a running install does, for the page that doesn't show its row.
    pub fn at_work(&self) -> Option<String> {
        match self.at_work.as_ref().map(|work| &work.step) {
            Some(Step::Running {
                title, progress, ..
            }) => Some(messages::installing_mod(title, *progress)),
            _ => None,
        }
    }

    pub fn can_install(&self) -> bool {
        self.at_work.is_none()
    }

    pub fn can_cancel(&self) -> bool {
        !matches!(
            self.at_work.as_ref().map(|work| &work.step),
            Some(Step::Running {
                is_cancelled: true,
                ..
            })
        )
    }

    /// "Mods for Minecraft 1.21.1 with Fabric". While others are on the page, it also says that new ones
    /// are looked for.
    pub fn heading(&self) -> String {
        let Some(view) = &self.view else {
            return String::new();
        };
        let has_old_ones = view.hits.as_ref().is_some_and(|hits| !hits.is_empty());
        let is_new = view.is_searching && view.asked.offset == 0;
        messages::mods_for(&made_for(&view.installation), is_new && has_old_ones)
    }

    /// Mods can be searched for only when something loads them.
    pub fn can_search(&self) -> bool {
        self.view.as_ref().is_some_and(View::has_loader)
    }

    pub fn is_searching(&self) -> bool {
        self.view.as_ref().is_some_and(|view| view.is_searching)
    }

    /// Changes with every search that starts a new list.
    pub fn searched_for(&self) -> &str {
        self.view.as_ref().map_or("", |view| &view.asked.text)
    }

    pub fn rows(&self) -> Vec<Row> {
        let Some(view) = &self.view else {
            return Vec::new();
        };
        let work = self.at_work.as_ref();
        let work = work.filter(|work| work.installation == view.installation.id);
        let hits = view.hits.iter().flatten();
        hits.map(|hit| view.row(hit, work.filter(|work| work.project == hit.project_id)))
            .collect()
    }

    pub fn has_more(&self) -> bool {
        self.view.as_ref().is_some_and(|view| {
            let shown = view.hits.as_ref().map_or(0, Vec::len);
            shown > 0 && (shown as u64) < view.total
        })
    }

    /// Where the results would be. Empty when there are some.
    pub fn in_their_place(&self) -> String {
        let Some(view) = &self.view else {
            return String::new();
        };
        match &view.hits {
            _ if !view.has_loader() => messages::ADD_A_LOADER.to_owned(),
            _ if view.lost.is_some() => String::new(),
            None => messages::SEARCHING.to_owned(),
            Some(hits) if hits.is_empty() => {
                messages::no_mods_match(&view.asked.text, &made_for(&view.installation))
            }
            Some(_) => String::new(),
        }
    }

    /// Why nothing was found out. Another try may help.
    pub fn lost(&self) -> Option<&Failure> {
        self.view.as_ref()?.lost.as_ref()
    }

    /// Why a mod wasn't installed.
    pub fn problem(&self) -> Option<&Failure> {
        self.view.as_ref()?.problem.as_ref()
    }

    /// What the last install left as it was, a line for each mod.
    pub fn notes(&self) -> String {
        let kept = self.view.iter().flat_map(|view| &view.kept);
        kept.map(Kept::sentence).collect::<Vec<_>>().join("\n")
    }

    /// What will be done, to be agreed to. Nothing is downloaded before that.
    pub fn question(&self) -> Option<String> {
        match &self.at_work.as_ref()?.step {
            Step::Asking(plan) => Some(messages::install_question(plan)),
            _ => None,
        }
    }
}

impl View {
    fn new(installation: Installation) -> Self {
        Self {
            installation,
            text: String::new(),
            asked: Page::default(),
            is_searching: false,
            hits: None,
            total: 0,
            lost: None,
            known: HashSet::new(),
            versions: HashMap::new(),
            failed: HashSet::new(),
            problem: None,
            kept: Vec::new(),
        }
    }

    fn has_loader(&self) -> bool {
        !accepted_loaders(&self.installation).is_empty()
    }

    fn handle(&mut self, event: Event) -> Option<Effect> {
        match event {
            Event::Type(text) => {
                self.text = text;
                return Some(Effect::WaitForMore);
            }
            Event::StoppedTyping => {
                let is_news = self.text.trim() != self.asked.text;
                return is_news.then(|| self.search(0));
            }
            Event::Retry => return Some(self.search(self.asked.offset)),
            Event::More if !self.is_searching => {
                let shown = self.hits.as_ref().map_or(0, Vec::len);
                return Some(self.search(shown as u64));
            }
            Event::PickVersion { project, choice } => return self.pick(project, &choice),
            Event::Found { page, found } if self.is_searching && page == self.asked => {
                self.take(page, found)
            }
            Event::Known {
                installation,
                projects,
            } if installation == self.installation.id => self.known.extend(projects),
            Event::Versions { project, versions } => match versions {
                Ok(versions) => {
                    let newest = newest(&versions).map(|newest| newest.id.clone());
                    let is_newest = |version: &Version| Some(&version.id) == newest.as_ref();
                    let chosen = versions.iter().position(is_newest).unwrap_or(0);
                    let listed = Versions::Listed { versions, chosen };
                    self.versions.insert(project, listed);
                }
                Err(failure) => {
                    self.versions.remove(&project);
                    self.problem = Some(failure);
                }
            },
            // Too late, or for another installation.
            _ => {}
        }
        None
    }

    fn search(&mut self, offset: u64) -> Effect {
        self.asked = Page {
            text: match offset {
                0 => self.text.trim().to_owned(),
                _ => self.asked.text.clone(),
            },
            offset,
        };
        self.is_searching = true;
        self.lost = None;
        Effect::Search(self.installation.clone(), self.asked.clone())
    }

    fn take(&mut self, page: Page, found: Result<SearchPage, Failure>) {
        self.is_searching = false;
        if page.offset == 0 {
            self.hits = None;
        }
        match found {
            Ok(found) => {
                self.total = found.total_hits;
                let hits = self.hits.get_or_insert_default();
                // The order can change between two pages.
                let is_new = |hit: &Hit| hits.iter().all(|old| old.project_id != hit.project_id);
                let new: Vec<Hit> = found.hits.into_iter().filter(is_new).collect();
                if new.is_empty() {
                    self.total = hits.len() as u64;
                }
                hits.extend(new);
            }
            Err(failure) => self.lost = Some(failure),
        }
    }

    fn pick(&mut self, project: String, choice: &str) -> Option<Effect> {
        match self.versions.get_mut(&project) {
            None if choice == OTHERS => {
                self.versions.insert(project.clone(), Versions::Loading);
                self.problem = None;
                return Some(Effect::ListVersions(self.installation.clone(), project));
            }
            Some(Versions::Listed { versions, chosen }) => {
                if let Some(place) = versions.iter().position(|version| version.id == choice) {
                    *chosen = place;
                }
            }
            _ => {}
        }
        None
    }

    fn row(&self, hit: &Hit, work: Option<&AtWork>) -> Row {
        let (state, about) = match work.map(|work| &work.step) {
            Some(Step::Planning) => (State::AtWork, messages::LOOKING_UP.to_owned()),
            Some(Step::Running { progress, .. }) => {
                (State::AtWork, messages::installing(*progress))
            }
            _ if self.known.contains(&hit.project_id) => (State::Installed, credits(hit)),
            _ if self.failed.contains(&hit.project_id) => {
                (State::Failed, messages::NOT_INSTALLED.to_owned())
            }
            _ => (State::Offered, credits(hit)),
        };
        let (version, versions, chosen) = match self.versions.get(&hit.project_id) {
            Some(Versions::Listed { versions, chosen }) => {
                let newest = newest(versions).map(|newest| &newest.id);
                let choices = versions.iter().map(|one| {
                    let note = about_version(one.version_type, Some(&one.id) == newest);
                    Choice::new(&one.id, &one.version_number, note)
                });
                let text = versions
                    .get(*chosen)
                    .map(|chosen| chosen.version_number.clone());
                (text.unwrap_or_default(), choices.collect(), Some(*chosen))
            }
            not_listed => {
                let text = match not_listed {
                    Some(_) => messages::LOADING,
                    None => messages::NEWEST_VERSION,
                };
                let choices = vec![
                    Choice::new("", messages::NEWEST_VERSION, ""),
                    Choice::new(OTHERS, messages::OTHER_VERSIONS, ""),
                ];
                (text.to_owned(), choices, Some(0))
            }
        };
        Row {
            id: hit.project_id.clone(),
            title: hit.title.clone(),
            about,
            description: hit
                .description
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" "),
            state,
            version,
            versions,
            chosen,
        }
    }
}

fn credits(hit: &Hit) -> String {
    messages::credits(&hit.author, hit.downloads)
}

fn about_version(kind: VersionType, is_newest: bool) -> String {
    let newest = if is_newest { "newest" } else { "" };
    let words = [newest, messages::unfinished(kind)];
    let words: Vec<&str> = words.into_iter().filter(|word| !word.is_empty()).collect();
    words.join(", ")
}

#[cfg(test)]
mod tests;
