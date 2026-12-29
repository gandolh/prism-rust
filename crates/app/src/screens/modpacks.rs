//! The other view of the Installations screen: finding a modpack on Modrinth, or opening one from a file,
//! and making an installation of it. One pack is installed at a time, and it goes on while another page
//! is shown.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use prism_rust_core::installation::Installation;
use prism_rust_core::loader::{LoaderKind, accepted_mod_loaders};
use prism_rust_core::modplatform::modrinth::{
    Choices, Hit, Pack, PackPlan, SearchPage, Version, VersionType,
};
use prism_rust_core::task::Progress;

use super::Choice;
use crate::messages::{self, Failure};
use crate::picker::Picked;

/// The row of a pack's versions that asks for the others. No version has such an id.
const OTHERS: &str = "other versions";

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    // From the page. A pack is named by its project's id.
    Open,
    Back,
    Type(String),
    /// Nothing was typed for a moment.
    StoppedTyping,
    /// A version of the game, or nothing for any.
    PickGame(String),
    Retry,
    More,
    PickVersion {
        project: String,
        choice: String,
    },
    Install(String),
    OpenFile,
    Cancel,
    // From the questions.
    Tick {
        path: String,
        on: bool,
    },
    Yes,
    No,
    // From the workers.
    /// The releases this build plays, the newest first.
    Games(Vec<String>),
    Picked(Picked),
    Found {
        page: Page,
        found: Result<SearchPage, Failure>,
    },
    /// The one to recommend first.
    Versions {
        project: String,
        game: Option<String>,
        versions: Result<Vec<Version>, Failure>,
    },
    /// `None` when it was cancelled.
    Read(Result<Option<Pack>, Failure>),
    Progress(Progress),
    /// `None` when it was cancelled. The new list of installations came before this.
    Ended(Result<Option<Installation>, Failure>),
}

/// What the caller has to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Say [`Event::StoppedTyping`] when a moment has passed since the last one of these.
    WaitForMore,
    Search(Page),
    ListVersions {
        project: String,
        game: Option<String>,
    },
    AskForFile,
    /// Download the pack's own file and read it.
    Fetch {
        project: String,
        /// `None` for the first one listed for this game.
        version: Option<Version>,
        game: Option<String>,
    },
    ReadFile(PathBuf),
    Install(Pack, Choices),
    CancelJob,
    /// Its file may be a download that is deleted with it, which can take a moment.
    Discard(Pack),
}

/// One page of the results.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Page {
    pub text: String,
    pub game: Option<String>,
    /// How many results come before it.
    pub offset: u64,
}

#[derive(Default)]
pub struct ModpacksScreen {
    /// `None` while the list of installations is shown.
    view: Option<View>,
    at_work: Option<AtWork>,
    /// Why the last pack wasn't installed.
    problem: Option<Failure>,
    /// Which one was.
    note: String,
    games: Vec<String>,
    /// The Play screen is starting a game.
    game_starts: bool,
}

#[derive(Default)]
struct View {
    /// As it is in the field.
    text: String,
    game: Option<String>,
    /// What was asked for last. An answer to anything else comes too late.
    asked: Page,
    is_searching: bool,
    /// `None` until something was found or not found.
    hits: Option<Vec<Hit>>,
    total: u64,
    /// Why there is no answer.
    lost: Option<Failure>,
    versions: HashMap<String, Versions>,
    /// The packs whose install failed.
    failed: HashSet<String>,
}

enum Versions {
    Loading,
    Listed {
        versions: Vec<Version>,
        /// Its place in them.
        chosen: usize,
    },
}

struct AtWork {
    /// `None` for a pack from a file.
    project: Option<String>,
    title: String,
    step: Step,
}

enum Step {
    /// The file dialog is open.
    Picking,
    Reading {
        is_cancelled: bool,
    },
    Choosing {
        pack: Pack,
        optional: Vec<String>,
    },
    /// Whether the hosts in these choices may be asked.
    Asking(Pack, Choices),
    Running {
        progress: Progress,
        is_cancelled: bool,
    },
}

/// A result as the page shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub title: String,
    /// Under the title: who made it and what for, or what is being done with it.
    pub about: String,
    pub description: String,
    pub state: State,
    pub version: String,
    pub versions: Vec<Choice>,
    /// The place of `version` in `versions`.
    pub chosen: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Offered,
    /// Its install failed, and it is offered again.
    Failed,
    AtWork,
}

/// A file the player may have or leave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Optional {
    pub path: String,
    pub text: String,
    pub on: bool,
}

impl ModpacksScreen {
    pub fn handle(&mut self, event: Event) -> Option<Effect> {
        match event {
            Event::Games(games) => self.games = games,
            Event::Open => {
                self.forget_the_last();
                return Some(self.view.insert(View::default()).search(0));
            }
            Event::Back => {
                self.forget_the_last();
                self.view = None;
                // An install goes on, and nothing else does.
                let runs = matches!(self.step(), Some(Step::Running { .. }));
                return if runs { None } else { self.cancel() };
            }
            Event::Install(project) if self.can_install() => return self.fetch(project),
            Event::OpenFile if self.can_install() => {
                self.forget_the_last();
                self.at_work = Some(AtWork {
                    project: None,
                    title: String::new(),
                    step: Step::Picking,
                });
                return Some(Effect::AskForFile);
            }
            Event::Install(_) | Event::OpenFile => {}
            Event::Cancel | Event::No => return self.cancel(),
            Event::Tick { path, on } => {
                if let Some(Step::Choosing { optional, .. }) = self.step() {
                    optional.retain(|one| *one != path);
                    if on {
                        optional.push(path);
                    }
                }
            }
            Event::Yes => return self.agree(),
            Event::Picked(picked) => return self.take_file(picked),
            Event::Read(read) => return self.take_pack(read),
            Event::Progress(news) => {
                if let Some(Step::Running { progress, .. }) = self.step() {
                    *progress = news;
                }
            }
            Event::Ended(ended) => match ended {
                Ok(Some(made)) => {
                    self.at_work = None;
                    self.note = messages::pack_installed(&made.name);
                }
                Ok(None) => self.at_work = None,
                Err(failure) => self.fail(failure),
            },
            Event::Versions {
                versions: Err(failure),
                project,
                ..
            } => {
                if let Some(view) = &mut self.view {
                    view.versions.remove(&project);
                    self.problem = Some(failure);
                }
            }
            other => return self.view.as_mut()?.handle(other),
        }
        None
    }

    fn step(&mut self) -> Option<&mut Step> {
        self.at_work.as_mut().map(|work| &mut work.step)
    }

    fn forget_the_last(&mut self) {
        self.problem = None;
        self.note.clear();
    }

    /// A job ends by itself once it is told to, and says so.
    fn cancel(&mut self) -> Option<Effect> {
        if let Some(Step::Reading { is_cancelled } | Step::Running { is_cancelled, .. }) =
            self.step()
        {
            *is_cancelled = true;
            return Some(Effect::CancelJob);
        }
        match self.at_work.take()?.step {
            Step::Choosing { pack, .. } | Step::Asking(pack, _) => Some(Effect::Discard(pack)),
            _ => None,
        }
    }

    fn fail(&mut self, failure: Failure) {
        let project = self.at_work.take().and_then(|work| work.project);
        if let (Some(view), Some(project)) = (&mut self.view, project) {
            view.failed.insert(project);
        }
        self.problem = Some(failure);
    }

    fn fetch(&mut self, project: String) -> Option<Effect> {
        self.forget_the_last();
        let view = self.view.as_mut()?;
        view.failed.remove(&project);
        let version = match view.versions.get(&project) {
            Some(Versions::Listed { versions, chosen }) => versions.get(*chosen).cloned(),
            _ => None,
        };
        let mut hits = view.hits.iter().flatten();
        let hit = hits.find(|hit| hit.project_id == project)?;
        self.at_work = Some(AtWork {
            project: Some(project.clone()),
            title: hit.title.clone(),
            step: Step::Reading {
                is_cancelled: false,
            },
        });
        Some(Effect::Fetch {
            project,
            version,
            game: view.game.clone(),
        })
    }

    fn take_file(&mut self, picked: Picked) -> Option<Effect> {
        let work = self.at_work.as_mut();
        // The player may have left since the dialog opened.
        let work = work.filter(|work| matches!(work.step, Step::Picking))?;
        match picked {
            Picked::File(file) => {
                let name = file.file_name().unwrap_or_default();
                work.title = name.to_string_lossy().into_owned();
                work.step = Step::Reading {
                    is_cancelled: false,
                };
                return Some(Effect::ReadFile(file));
            }
            Picked::Nothing => self.at_work = None,
            Picked::NotOpened => self.fail(Failure::plain(messages::NO_PACK_PICKER)),
        }
        None
    }

    fn take_pack(&mut self, read: Result<Option<Pack>, Failure>) -> Option<Effect> {
        let work = self.at_work.as_mut()?;
        let Step::Reading { is_cancelled } = work.step else {
            return None;
        };
        match read {
            Ok(Some(pack)) if !is_cancelled => {
                work.title.clone_from(&pack.plan.name);
                if pack.plan.optional.is_empty() {
                    return self.go_on(pack, Vec::new());
                }
                let optional = Vec::new();
                work.step = Step::Choosing { pack, optional };
            }
            Err(failure) if !is_cancelled => self.fail(failure),
            // The cancel came too late for the worker.
            late => {
                self.at_work = None;
                return late.ok().flatten().map(Effect::Discard);
            }
        }
        None
    }

    /// Installs, unless there are hosts to ask about first.
    fn go_on(&mut self, pack: Pack, optional: Vec<String>) -> Option<Effect> {
        let hosts = pack.plan.foreign_hosts(&optional);
        let has_foreign = !hosts.is_empty();
        let choices = Choices { optional, hosts };
        if has_foreign {
            *self.step()? = Step::Asking(pack, choices);
            return None;
        }
        self.run(pack, choices)
    }

    fn run(&mut self, pack: Pack, choices: Choices) -> Option<Effect> {
        *self.step()? = Step::Running {
            progress: Progress::default(),
            is_cancelled: false,
        };
        Some(Effect::Install(pack, choices))
    }

    fn agree(&mut self) -> Option<Effect> {
        if self.game_starts {
            return None;
        }
        match self.step()? {
            Step::Choosing { pack, optional } => {
                let (pack, optional) = (pack.clone(), optional.clone());
                self.go_on(pack, optional)
            }
            Step::Asking(pack, choices) => {
                let (pack, choices) = (pack.clone(), choices.clone());
                self.run(pack, choices)
            }
            _ => None,
        }
    }

    /// While a game is being started, nothing is installed.
    pub fn set_game_starts(&mut self, starts: bool) {
        self.game_starts = starts;
    }

    pub fn is_open(&self) -> bool {
        self.view.is_some()
    }

    /// Whether a pack is on its way.
    pub fn is_busy(&self) -> bool {
        let step = self.at_work.as_ref().map(|work| &work.step);
        matches!(step, Some(Step::Reading { .. } | Step::Running { .. }))
    }

    pub fn can_install(&self) -> bool {
        self.at_work.is_none() && !self.game_starts
    }

    pub fn can_agree(&self) -> bool {
        !self.game_starts
    }

    pub fn can_cancel(&self) -> bool {
        let step = self.at_work.as_ref().map(|work| &work.step);
        !matches!(
            step,
            Some(
                Step::Reading { is_cancelled: true }
                    | Step::Running {
                        is_cancelled: true,
                        ..
                    }
            )
        )
    }

    /// What is being done, unless one of the rows says it.
    pub fn at_work(&self) -> Option<String> {
        let work = self.at_work.as_ref()?;
        let what = work.step.words()?;
        let hits = self.view.iter().flat_map(|view| &view.hits).flatten();
        let mut ids = hits.map(|hit| &hit.project_id);
        let has_row = ids.any(|id| Some(id) == work.project.as_ref());
        (!has_row).then(|| messages::pack_at_work(&work.title, &what))
    }

    pub fn problem(&self) -> Option<&Failure> {
        self.problem.as_ref()
    }

    pub fn note(&self) -> &str {
        &self.note
    }

    /// The filter's rows.
    pub fn games(&self) -> Vec<Choice> {
        let any = Choice::new("", messages::ANY_GAME, "");
        let games = self.games.iter().map(|game| Choice::new(game, game, ""));
        std::iter::once(any).chain(games).collect()
    }

    /// The filter's version. Empty for any.
    pub fn game(&self) -> &str {
        let game = self.view.as_ref().and_then(|view| view.game.as_deref());
        game.unwrap_or_default()
    }

    pub fn is_searching(&self) -> bool {
        self.view.as_ref().is_some_and(|view| view.is_searching)
    }

    /// Changes with every search that starts a new list.
    pub fn searched_for(&self) -> String {
        self.view.as_ref().map_or_else(String::new, |view| {
            let Page { text, game, .. } = &view.asked;
            format!("{} {text}", game.as_deref().unwrap_or_default())
        })
    }

    pub fn rows(&self) -> Vec<Row> {
        let Some(view) = &self.view else {
            return Vec::new();
        };
        let work = self.at_work.as_ref();
        let hits = view.hits.iter().flatten();
        hits.map(|hit| {
            let work = work.filter(|work| work.project.as_ref() == Some(&hit.project_id));
            view.row(hit, work, &self.games)
        })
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
            _ if view.lost.is_some() => String::new(),
            None => messages::SEARCHING.to_owned(),
            Some(hits) if hits.is_empty() => {
                messages::no_packs_match(&view.asked.text, view.asked.game.as_deref())
            }
            Some(_) => String::new(),
        }
    }

    /// Why nothing was found out. Another try may help.
    pub fn lost(&self) -> Option<&Failure> {
        self.view.as_ref()?.lost.as_ref()
    }

    /// The optional files to choose from, under a line about them.
    pub fn optional(&self) -> Option<(String, Vec<Optional>)> {
        let Step::Choosing { pack, optional } = &self.at_work.as_ref()?.step else {
            return None;
        };
        let files = pack.plan.optional.iter().map(|file| Optional {
            path: file.path.clone(),
            text: messages::optional_file(&file.path, file.size),
            on: optional.contains(&file.path),
        });
        Some((messages::choose_files(&pack.plan.name), files.collect()))
    }

    /// Whether other hosts may be asked. Nothing is downloaded from any before that.
    pub fn question(&self) -> Option<String> {
        match &self.at_work.as_ref()?.step {
            Step::Asking(_, choices) => Some(PackPlan::hosts_question(&choices.hosts)),
            _ => None,
        }
    }
}

impl Step {
    fn words(&self) -> Option<String> {
        match self {
            Self::Reading { .. } => Some(messages::GETTING_PACK.to_owned()),
            Self::Running { progress, .. } => Some(messages::installing_pack(*progress)),
            Self::Picking | Self::Choosing { .. } | Self::Asking(..) => None,
        }
    }
}

impl View {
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
            Event::PickGame(game) => {
                let game = Some(game).filter(|game| !game.is_empty());
                if game != self.game {
                    self.game = game;
                    // They were for the other game.
                    self.versions.clear();
                    return Some(self.search(0));
                }
            }
            Event::Retry => return Some(self.search(self.asked.offset)),
            Event::More if !self.is_searching => {
                let shown = self.hits.as_ref().map_or(0, Vec::len);
                return Some(self.search(shown as u64));
            }
            Event::PickVersion { project, choice } => return self.pick(project, &choice),
            Event::Found { page, found } if self.is_searching && page == self.asked => {
                self.take(page, found);
            }
            Event::Versions {
                project,
                game,
                versions: Ok(versions),
            } if game == self.game => {
                let listed = Versions::Listed {
                    versions,
                    chosen: 0,
                };
                self.versions.insert(project, listed);
            }
            // Too late.
            _ => {}
        }
        None
    }

    fn search(&mut self, offset: u64) -> Effect {
        self.asked = match offset {
            0 => Page {
                text: self.text.trim().to_owned(),
                game: self.game.clone(),
                offset,
            },
            _ => Page {
                offset,
                ..self.asked.clone()
            },
        };
        self.is_searching = true;
        self.lost = None;
        Effect::Search(self.asked.clone())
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
                let game = self.game.clone();
                return Some(Effect::ListVersions { project, game });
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

    /// `games` are the ones this build plays, the newest first.
    fn row(&self, hit: &Hit, work: Option<&AtWork>, games: &[String]) -> Row {
        let mut plays_on = plays_on(&hit.versions, &hit.categories, self.game.as_ref(), games);
        let (version, versions, chosen) = match self.versions.get(&hit.project_id) {
            Some(Versions::Listed { versions, chosen }) if !versions.is_empty() => {
                let about = |one: &Version| {
                    self::plays_on(&one.game_versions, &one.loaders, self.game.as_ref(), games)
                };
                let choices = versions.iter().enumerate().map(|(place, one)| {
                    let note = about_version(&about(one), one.version_type, place == 0);
                    Choice::new(&one.id, &one.version_number, note)
                });
                let chosen_one = &versions[*chosen];
                plays_on = about(chosen_one);
                let text = chosen_one.version_number.clone();
                (text, choices.collect(), *chosen)
            }
            not_listed => {
                let text = match not_listed {
                    Some(Versions::Loading) => messages::LOADING,
                    _ => messages::NEWEST_VERSION,
                };
                let choices = vec![
                    Choice::new("", messages::NEWEST_VERSION, ""),
                    Choice::new(OTHERS, messages::OTHER_VERSIONS, ""),
                ];
                (text.to_owned(), choices, 0)
            }
        };
        let (state, about) = match work.map(|work| &work.step) {
            Some(step) => {
                let words = step.words();
                (
                    State::AtWork,
                    words.unwrap_or(messages::GETTING_PACK.to_owned()),
                )
            }
            None if self.failed.contains(&hit.project_id) => {
                (State::Failed, messages::NOT_INSTALLED.to_owned())
            }
            None => (State::Offered, format!("by {}, for {plays_on}", hit.author)),
        };
        let description = hit.description.split_whitespace().collect::<Vec<_>>();
        Row {
            id: hit.project_id.clone(),
            title: hit.title.clone(),
            about,
            description: description.join(" "),
            state,
            version,
            versions,
            chosen,
        }
    }
}

/// "Minecraft 1.21.1 with Fabric": the filter's version of the game, or the newest of these. `names`
/// has Modrinth's names of the loaders, and maybe other words.
fn plays_on(own: &[String], names: &[String], filter: Option<&String>, games: &[String]) -> String {
    let newest = || games.iter().find(|game| own.contains(game));
    let game = filter.or_else(newest).or(own.last());
    let is_named = |kind: &LoaderKind| {
        let name = accepted_mod_loaders(*kind, "").first();
        name.is_some_and(|name| names.iter().any(|one| one == name))
    };
    let loaders = LoaderKind::ALL.into_iter().filter(is_named);
    let loaders: Vec<&str> = loaders.map(LoaderKind::name).collect();
    messages::pack_plays_on(game.map_or("", |game| game), &loaders)
}

fn about_version(plays_on: &str, kind: VersionType, is_newest: bool) -> String {
    let newest = if is_newest { "newest" } else { "" };
    // A picker's row has little room.
    let plays_on = plays_on.trim_start_matches("Minecraft ");
    let words = [newest, messages::unfinished(kind), plays_on];
    let words: Vec<&str> = words.into_iter().filter(|word| !word.is_empty()).collect();
    words.join(", ")
}

#[cfg(test)]
mod tests;
