//! The Play screen: which version, who plays, and one job at a time from Play to the game's end.
//! [`PlayScreen::handle`] takes what happened and says what to do; it does nothing by itself.

use std::path::PathBuf;

use prism_rust_core::error::ErrorKind;
use prism_rust_core::launch::{GameExit, LaunchProfile};
use prism_rust_core::meta::manifest::{VersionManifest, VersionSupport, VersionType};
use prism_rust_core::task::{Progress, Stage};

use crate::messages::{self, Failure};

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    // From the window.
    Play,
    Cancel,
    Retry,
    Choose(String),
    ShowSnapshots(bool),
    Rename(String),
    Close,
    // From the workers.
    Listed(Result<Versions, Failure>),
    Progress(Progress),
    Started,
    /// The job ended because it was cancelled.
    Stopped,
    Failed(Failure),
    Exited {
        exit: GameExit,
        output: PathBuf,
    },
}

/// What the caller has to do, in order.
#[derive(Debug, PartialEq, Eq)]
pub enum Effect {
    LoadVersions,
    Start {
        version: String,
        profile: LaunchProfile,
    },
    CancelJob,
    CloseWindow,
    OpenWindow,
    Quit,
}

/// The versions this build plays, newest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Versions {
    latest: String,
    all: Vec<Listed>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Listed {
    id: String,
    snapshot: bool,
}

impl From<VersionManifest> for Versions {
    fn from(manifest: VersionManifest) -> Self {
        let playable = manifest
            .versions
            .into_iter()
            .filter(|entry| entry.support() == VersionSupport::Playable);
        Self {
            latest: manifest.latest.release,
            all: playable
                .map(|entry| Listed {
                    snapshot: entry.kind != VersionType::Release,
                    id: entry.id,
                })
                .collect(),
        }
    }
}

impl Versions {
    fn find(&self, id: &str) -> Option<&Listed> {
        self.all.iter().find(|version| version.id == id)
    }

    /// Mojang's latest release, or the first one listed should that be missing.
    fn latest_release(&self) -> Option<String> {
        let latest = self.find(&self.latest);
        let version = latest.or_else(|| self.all.iter().find(|version| !version.snapshot));
        version.map(|version| version.id.clone())
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    LoadingVersions,
    NoVersions,
    Ready,
    Working {
        progress: Progress,
        stopping: bool,
    },
    /// The game runs and there is no window.
    Playing,
}

pub struct PlayScreen {
    phase: Phase,
    versions: Versions,
    snapshots: bool,
    chosen: Option<String>,
    name: String,
    /// Chosen and played as soon as the list is there.
    autoplay: Option<String>,
    status: String,
    problem: Option<Failure>,
    /// The player closed the window while a job ran: quit when the job, or its game, has ended.
    closing: bool,
}

impl PlayScreen {
    /// It starts out loading the versions, so the caller does that first.
    pub fn new(last_version: Option<String>, name: String, autoplay: Option<String>) -> Self {
        Self {
            phase: Phase::LoadingVersions,
            versions: Versions::default(),
            snapshots: false,
            chosen: last_version,
            name,
            autoplay,
            status: String::new(),
            problem: None,
            closing: false,
        }
    }

    pub fn handle(&mut self, event: Event) -> Vec<Effect> {
        match event {
            Event::Play if self.phase == Phase::Ready => return self.play(),
            Event::Choose(version) if self.phase == Phase::Ready => self.chosen = Some(version),
            Event::ShowSnapshots(on) if self.phase == Phase::Ready => {
                self.snapshots = on;
                self.choose_a_shown_one();
            }
            Event::Rename(name) if self.phase == Phase::Ready => self.name = name,
            Event::Retry if self.phase == Phase::NoVersions => {
                self.phase = Phase::LoadingVersions;
                self.problem = None;
                return vec![Effect::LoadVersions];
            }
            Event::Cancel => return self.cancel(),
            Event::Close => return self.close(),
            Event::Listed(Ok(versions)) => return self.list(versions),
            Event::Listed(Err(failure)) => {
                self.phase = Phase::NoVersions;
                self.problem = Some(Failure {
                    words: format!("{}\n{}", messages::LIST_FAILED, failure.words),
                    ..failure
                });
            }
            Event::Progress(newest) => {
                if let Phase::Working { progress, .. } = &mut self.phase {
                    *progress = newest;
                }
            }
            Event::Started => {
                self.phase = Phase::Playing;
                return if self.closing {
                    Vec::new()
                } else {
                    vec![Effect::CloseWindow]
                };
            }
            Event::Stopped => {
                self.status = ErrorKind::Cancelled.sentence().to_owned();
                return self.ready_again();
            }
            Event::Failed(failure) => {
                self.problem = Some(failure);
                return self.ready_again();
            }
            Event::Exited { exit, output } => {
                self.status = messages::ended(exit, &output);
                let mut effects = self.ready_again();
                if effects.is_empty() {
                    effects.push(Effect::OpenWindow);
                }
                return effects;
            }
            // Asked for by a control that was on its way out.
            Event::Play
            | Event::Choose(_)
            | Event::ShowSnapshots(_)
            | Event::Rename(_)
            | Event::Retry => {}
        }
        Vec::new()
    }

    fn list(&mut self, versions: Versions) -> Vec<Effect> {
        self.phase = Phase::Ready;
        self.versions = versions;
        if let Some(version) = self.autoplay.take() {
            self.snapshots = self.is_snapshot(&version);
            // One that isn't listed is chosen too: the job says what is wrong with it.
            self.chosen = Some(version);
            return self.play();
        }
        if let Some(last) = &self.chosen {
            self.snapshots = self.is_snapshot(last);
        }
        self.choose_a_shown_one();
        Vec::new()
    }

    fn is_snapshot(&self, id: &str) -> bool {
        self.versions.find(id).is_some_and(|found| found.snapshot)
    }

    /// Keeps the choice if the picker shows it.
    fn choose_a_shown_one(&mut self) {
        if self.chosen_row().is_none() {
            self.chosen = self.versions.latest_release();
        }
    }

    fn play(&mut self) -> Vec<Effect> {
        let Some(version) = self.chosen.clone() else {
            return Vec::new();
        };
        self.status.clear();
        match self.profile() {
            Ok(profile) => {
                self.problem = None;
                self.phase = Phase::Working {
                    progress: Progress::default(),
                    stopping: false,
                };
                vec![Effect::Start { version, profile }]
            }
            Err(failure) => {
                self.problem = Some(failure);
                Vec::new()
            }
        }
    }

    #[cfg(feature = "dev-offline")]
    fn profile(&self) -> Result<LaunchProfile, Failure> {
        prism_rust_core::launch::offline::check_name(&self.name)
            .map_err(|err| Failure::plain(err.sentence()))?;
        Ok(LaunchProfile::Offline {
            name: self.name.clone(),
        })
    }

    #[cfg(not(feature = "dev-offline"))]
    fn profile(&self) -> Result<LaunchProfile, Failure> {
        Err(Failure::plain(messages::SIGN_IN))
    }

    fn cancel(&mut self) -> Vec<Effect> {
        match &mut self.phase {
            Phase::Working { stopping, .. } if !*stopping => {
                *stopping = true;
                vec![Effect::CancelJob]
            }
            _ => Vec::new(),
        }
    }

    fn close(&mut self) -> Vec<Effect> {
        if !matches!(self.phase, Phase::Working { .. }) {
            return vec![Effect::Quit];
        }
        self.closing = true;
        vec![Effect::CancelJob, Effect::CloseWindow]
    }

    fn ready_again(&mut self) -> Vec<Effect> {
        self.phase = Phase::Ready;
        if self.closing {
            vec![Effect::Quit]
        } else {
            Vec::new()
        }
    }

    /// The picker's rows.
    pub fn rows(&self) -> impl Iterator<Item = &str> {
        let shown = self.versions.all.iter();
        shown
            .filter(|version| self.snapshots || !version.snapshot)
            .map(|version| version.id.as_str())
    }

    pub fn chosen_row(&self) -> Option<usize> {
        let chosen = self.chosen.as_deref()?;
        self.rows().position(|id| id == chosen)
    }

    /// Empty until the list is there.
    pub fn version(&self) -> &str {
        match self.phase {
            Phase::LoadingVersions | Phase::NoVersions => "",
            _ => self.chosen.as_deref().unwrap_or_default(),
        }
    }

    pub fn picker_text(&self) -> &str {
        match self.phase {
            Phase::LoadingVersions => messages::LOADING_VERSIONS,
            _ if self.version().is_empty() => messages::NO_VERSIONS,
            _ => self.version(),
        }
    }

    pub fn snapshots(&self) -> bool {
        self.snapshots
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether the version and the name can be changed.
    pub fn can_choose(&self) -> bool {
        self.phase == Phase::Ready
    }

    pub fn can_play(&self) -> bool {
        self.phase == Phase::Ready && self.chosen.is_some()
    }

    pub fn can_retry(&self) -> bool {
        self.phase == Phase::NoVersions
    }

    pub fn is_working(&self) -> bool {
        matches!(self.phase, Phase::Working { .. })
    }

    pub fn can_cancel(&self) -> bool {
        matches!(
            self.phase,
            Phase::Working {
                stopping: false,
                ..
            }
        )
    }

    /// Empty when there is nothing to say.
    pub fn status(&self) -> String {
        match self.phase {
            Phase::Working { progress, .. } => messages::working(progress),
            _ => self.status.clone(),
        }
    }

    /// From 0 to 1.
    pub fn progress(&self) -> f32 {
        let Phase::Working { progress, .. } = self.phase else {
            return 0.0;
        };
        let part = |done: u64, total: u64| done as f32 / total as f32;
        if progress.stage == Stage::Starting {
            1.0
        } else if progress.bytes_total > 0 {
            part(progress.bytes_done, progress.bytes_total)
        } else if progress.files_total > 0 {
            part(progress.files_done, progress.files_total)
        } else {
            0.0
        }
    }

    pub fn problem(&self) -> Option<&Failure> {
        self.problem.as_ref()
    }

    /// The version `--autoplay` named, while it still waits for the list.
    pub fn waiting_autoplay(&self) -> Option<&str> {
        self.autoplay.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn versions() -> Versions {
        let listed = |id: &str, snapshot| Listed {
            id: id.to_owned(),
            snapshot,
        };
        Versions {
            latest: "26.4.1".to_owned(),
            all: vec![
                listed("27w01a", true),
                listed("26.4.1", false),
                listed("26.4.1-rc-4", true),
                listed("1.16.5", false),
            ],
        }
    }

    fn screen(last_version: Option<&str>, autoplay: Option<&str>) -> PlayScreen {
        PlayScreen::new(
            last_version.map(str::to_owned),
            "Alex_01".to_owned(),
            autoplay.map(str::to_owned),
        )
    }

    fn ready(last_version: Option<&str>) -> PlayScreen {
        let mut screen = screen(last_version, None);
        assert_eq!(screen.handle(Event::Listed(Ok(versions()))), []);
        screen
    }

    fn rows(screen: &PlayScreen) -> Vec<&str> {
        screen.rows().collect()
    }

    fn failure() -> Failure {
        Failure {
            words: "It broke.".to_owned(),
            details: "how".to_owned(),
        }
    }

    #[test]
    fn only_playable_versions_are_listed() {
        let entry = |id: &str, kind: &str, released: &str| {
            format!(
                r#"{{"id": "{id}", "type": "{kind}", "url": "https://example.com/{id}.json",
                    "time": "{released}", "releaseTime": "{released}",
                    "sha1": "2e78ccd27d8b41f8450ba452a9d47689ee544578"}}"#
            )
        };
        let text = format!(
            r#"{{"latest": {{"release": "26.4.1", "snapshot": "27w01a"}}, "versions": [{}, {}, {}]}}"#,
            entry("27w01a", "snapshot", "2026-12-26T00:00:00+00:00"),
            entry("26.4.1", "release", "2026-12-17T00:00:00+00:00"),
            entry("b1.7.3", "old_beta", "2011-07-07T22:00:00+00:00"),
        );
        let manifest: VersionManifest = serde_json::from_str(&text).unwrap();
        let mut screen = screen(None, None);
        screen.handle(Event::Listed(Ok(manifest.into())));
        assert_eq!(rows(&screen), ["26.4.1"]);
        screen.handle(Event::ShowSnapshots(true));
        assert_eq!(rows(&screen), ["27w01a", "26.4.1"]);
    }

    #[test]
    fn it_loads_and_picks_the_latest_release() {
        let mut screen = screen(None, None);
        assert_eq!(screen.picker_text(), "Loading versions...");
        assert!(!screen.can_play() && !screen.can_choose());
        assert_eq!(screen.handle(Event::Play), []);

        screen.handle(Event::Listed(Ok(versions())));
        assert_eq!(rows(&screen), ["26.4.1", "1.16.5"]);
        assert_eq!(screen.version(), "26.4.1");
        assert_eq!(screen.chosen_row(), Some(0));
        assert!(screen.can_play() && screen.can_choose());
        assert_eq!(screen.status(), "");
    }

    #[test]
    fn the_version_played_last_is_picked_even_a_snapshot() {
        assert_eq!(ready(Some("1.16.5")).version(), "1.16.5");
        let snapshot = ready(Some("26.4.1-rc-4"));
        assert!(snapshot.snapshots());
        assert_eq!(snapshot.chosen_row(), Some(2));
        let gone = ready(Some("1.0"));
        assert_eq!(gone.version(), "26.4.1");
        assert!(!gone.snapshots());
    }

    #[test]
    fn hiding_snapshots_lets_go_of_a_chosen_one() {
        let mut screen = ready(None);
        screen.handle(Event::ShowSnapshots(true));
        assert_eq!(rows(&screen).len(), 4);
        assert_eq!(screen.version(), "26.4.1");
        screen.handle(Event::Choose("27w01a".to_owned()));
        assert_eq!(screen.chosen_row(), Some(0));
        screen.handle(Event::ShowSnapshots(false));
        assert_eq!(screen.version(), "26.4.1");
        screen.handle(Event::Choose("1.16.5".to_owned()));
        screen.handle(Event::ShowSnapshots(true));
        assert_eq!(screen.version(), "1.16.5");
    }

    #[test]
    fn a_list_that_failed_can_be_loaded_again() {
        let mut screen = screen(None, None);
        screen.handle(Event::Listed(Err(failure())));
        let problem = screen.problem().unwrap();
        assert_eq!(
            problem.words,
            "Couldn't load the list of versions.\nIt broke."
        );
        assert_eq!(problem.details, "how");
        assert_eq!(screen.picker_text(), "No versions");
        assert!(screen.can_retry() && !screen.can_play());

        assert_eq!(screen.handle(Event::Retry), [Effect::LoadVersions]);
        assert_eq!(screen.problem(), None);
        assert!(!screen.can_retry());
        screen.handle(Event::Listed(Ok(versions())));
        assert!(screen.can_play());
    }

    #[test]
    fn closing_an_idle_window_quits() {
        assert_eq!(ready(None).handle(Event::Close), [Effect::Quit]);
        assert_eq!(screen(None, None).handle(Event::Close), [Effect::Quit]);
    }

    #[cfg(not(feature = "dev-offline"))]
    #[test]
    fn without_an_account_play_starts_nothing() {
        let mut screen = ready(None);
        assert_eq!(screen.handle(Event::Play), []);
        assert_eq!(
            screen.problem().unwrap().words,
            "You need to sign in with a Microsoft account to play.\nThis build can't sign in yet."
        );
        assert!(screen.can_play() && !screen.is_working());
    }

    #[cfg(feature = "dev-offline")]
    mod dev_offline {
        use super::*;

        fn start(version: &str) -> [Effect; 1] {
            [Effect::Start {
                version: version.to_owned(),
                profile: LaunchProfile::Offline {
                    name: "Alex_01".to_owned(),
                },
            }]
        }

        fn working() -> PlayScreen {
            let mut screen = ready(None);
            assert_eq!(screen.handle(Event::Play), start("26.4.1"));
            screen
        }

        fn exited(code: i32) -> Event {
            Event::Exited {
                exit: GameExit::Code(code),
                output: PathBuf::from("output.log"),
            }
        }

        #[test]
        fn play_runs_one_job_and_shows_how_far_it_is() {
            let mut screen = working();
            assert_eq!(screen.status(), "Getting ready");
            assert!(screen.is_working() && screen.can_cancel());
            assert!(!screen.can_play() && !screen.can_choose());
            assert_eq!(screen.handle(Event::Play), []);

            screen.handle(Event::Progress(Progress {
                stage: Stage::DownloadingGame,
                files_done: 1234,
                files_total: 3912,
                bytes_done: 25,
                bytes_total: 100,
            }));
            assert_eq!(screen.status(), "Downloading the game: 1,234 / 3,912 files");
            assert!((screen.progress() - 0.25).abs() < 1e-6);
            screen.handle(Event::Progress(Progress {
                files_done: 1,
                files_total: 2,
                ..Progress::default()
            }));
            assert!((screen.progress() - 0.5).abs() < 1e-6);
        }

        #[test]
        fn cancel_is_asked_once_and_ends_in_stopped() {
            let mut screen = working();
            assert_eq!(screen.handle(Event::Cancel), [Effect::CancelJob]);
            assert!(!screen.can_cancel() && screen.is_working());
            assert_eq!(screen.handle(Event::Cancel), []);
            assert_eq!(screen.handle(Event::Stopped), []);
            assert_eq!(screen.status(), "Stopped.");
            assert_eq!(screen.problem(), None);
            assert!(screen.can_play());
            assert_eq!(screen.handle(Event::Play), start("26.4.1"));
            assert_eq!(screen.status(), "Getting ready");
        }

        #[test]
        fn the_window_goes_while_the_game_runs_and_comes_back_with_the_exit() {
            let mut screen = working();
            assert_eq!(screen.handle(Event::Started), [Effect::CloseWindow]);
            assert!(!screen.can_play());
            assert_eq!(screen.handle(exited(0)), [Effect::OpenWindow]);
            assert_eq!(screen.status(), "The game closed normally.");
            assert!(screen.can_play());

            screen.handle(Event::Play);
            screen.handle(Event::Started);
            assert_eq!(screen.handle(exited(1)), [Effect::OpenWindow]);
            assert_eq!(
                screen.status(),
                "The game stopped with an error (exit code 1). Its output is in output.log."
            );
        }

        #[test]
        fn a_failure_is_shown_until_play_is_pressed_again() {
            let mut screen = working();
            assert_eq!(screen.handle(Event::Failed(failure())), []);
            assert_eq!(screen.problem(), Some(&failure()));
            assert_eq!(screen.status(), "");
            assert!(screen.can_play() && !screen.can_retry());
            assert_eq!(screen.handle(Event::Play), start("26.4.1"));
            assert_eq!(screen.problem(), None);
        }

        #[test]
        fn a_name_the_game_refuses_starts_nothing() {
            let mut screen = ready(None);
            screen.handle(Event::Rename("no".to_owned()));
            assert_eq!(screen.handle(Event::Play), []);
            assert_eq!(
                screen.problem().unwrap().words,
                "A player name has 3 to 16 letters, digits or underscores."
            );
            screen.handle(Event::Rename("Alex_01".to_owned()));
            assert_eq!(screen.handle(Event::Play), start("26.4.1"));
        }

        #[test]
        fn closing_the_window_stops_the_job_before_it_quits() {
            let mut screen = working();
            let effects = screen.handle(Event::Close);
            assert_eq!(effects, [Effect::CancelJob, Effect::CloseWindow]);
            assert_eq!(screen.handle(Event::Stopped), [Effect::Quit]);

            let mut screen = working();
            screen.handle(Event::Close);
            assert_eq!(screen.handle(Event::Failed(failure())), [Effect::Quit]);
        }

        #[test]
        fn a_game_that_starts_while_the_window_closes_is_waited_for() {
            let mut screen = working();
            screen.handle(Event::Close);
            assert_eq!(screen.handle(Event::Started), []);
            assert_eq!(screen.handle(exited(0)), [Effect::Quit]);
        }

        #[test]
        fn autoplay_presses_play_once_when_the_list_is_there() {
            let mut screen = screen(Some("1.16.5"), Some("27w01a"));
            assert_eq!(screen.waiting_autoplay(), Some("27w01a"));
            let effects = screen.handle(Event::Listed(Ok(versions())));
            assert_eq!(effects, start("27w01a"));
            assert_eq!(screen.chosen_row(), Some(0));
            assert_eq!(screen.waiting_autoplay(), None);

            let mut screen = super::screen(None, Some("9.9"));
            let effects = screen.handle(Event::Listed(Ok(versions())));
            assert_eq!(effects, start("9.9"));
        }
    }
}
