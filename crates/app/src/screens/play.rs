//! The Play screen: which installation, who plays, and one job at a time from Play to the game's end.
//! [`PlayScreen::handle`] takes what happened and says what to do; it does nothing by itself.

use std::path::PathBuf;

use prism_rust_core::error::ErrorKind;
use prism_rust_core::installation::{Entry, Installation};
use prism_rust_core::launch::LaunchProfile;
use prism_rust_core::launch::crash::{Reason, Verdict};
use prism_rust_core::task::{Progress, Stage};

use super::Choice;
use crate::messages::{self, Failure};

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    // From the window.
    Play,
    Cancel,
    Retry,
    /// An installation, by its id.
    Choose(String),
    OpenCrashReport,
    OpenOutput,
    Dismiss,
    Close,
    // From the workers.
    /// What is on disk now.
    Listed(Result<Vec<Entry>, Failure>),
    /// Mojang's latest release, which a first start makes an installation of.
    Latest(Result<String, Failure>),
    /// Who plays, or why nobody can.
    Player(Result<LaunchProfile, Failure>),
    /// The accounts couldn't be read.
    NoAccounts(Failure),
    /// The player changed them, and with that perhaps what a start failed on.
    AccountsChanged,
    Progress(Progress),
    /// Core's words about the start, as they stand.
    Warning(String),
    Started,
    /// The job ended because it was cancelled.
    Stopped,
    Failed(Failure),
    Exited(Verdict),
    /// The system has nothing that opens this file.
    NotOpened(PathBuf),
}

/// What the caller has to do, in order.
#[derive(Debug, PartialEq)]
pub enum Effect {
    /// The installations, the versions, and the accounts should they not be read yet.
    Load,
    /// Make an installation of this version, because there is none at all.
    MakeFirst(String),
    /// The player's pick, by its id.
    Remember(String),
    Start {
        installation: Installation,
        profile: LaunchProfile,
    },
    OpenFile(PathBuf),
    CancelJob,
    CloseWindow,
    OpenWindow,
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    /// The installations aren't read yet, or there are none and the first one is on its way.
    Loading,
    Ready,
    Working {
        progress: Progress,
        stopping: bool,
    },
    /// The game runs and there is no window.
    Playing,
}

enum Player {
    /// The accounts aren't read yet.
    Unknown,
    /// They couldn't be.
    Unread(Failure),
    Known(Result<LaunchProfile, Failure>),
}

/// A start can warn of each damaged Java file. The log has every warning.
const MOST_WARNINGS: usize = 3;

pub struct PlayScreen {
    phase: Phase,
    /// The ones that can be played, by name. `None` until they are read.
    installations: Option<Vec<Installation>>,
    /// Nothing is on disk, not even an installation that can't be played.
    is_empty: bool,
    /// One is made as soon as the version is known, should there be none. Once.
    makes_first: bool,
    latest: Option<Result<String, Failure>>,
    /// An id, which may be gone.
    chosen: Option<String>,
    player: Player,
    /// An installation's name or id, played as soon as the installations and the player are known.
    autoplay: Option<String>,
    status: String,
    /// Of the last start. They stay when the game has closed: until then there is no window to read
    /// them in.
    warnings: Vec<String>,
    problem: Option<Failure>,
    /// How the last game ended, until the player has read it.
    crash: Option<Verdict>,
    not_opened: Option<Failure>,
    /// The player closed the window while a job ran: quit when the job, or its game, has ended.
    closing: bool,
}

impl PlayScreen {
    /// It starts out loading, so the caller does what [`Effect::Load`] says first.
    pub fn new(selected: Option<String>, autoplay: Option<String>) -> Self {
        Self {
            phase: Phase::Loading,
            installations: None,
            is_empty: false,
            makes_first: true,
            latest: None,
            chosen: selected,
            player: Player::Unknown,
            autoplay,
            status: String::new(),
            warnings: Vec::new(),
            problem: None,
            crash: None,
            not_opened: None,
            closing: false,
        }
    }

    pub fn handle(&mut self, event: Event) -> Vec<Effect> {
        match event {
            Event::Play if self.can_play() => return self.play(),
            Event::Choose(id) if self.phase == Phase::Ready => {
                self.chosen = Some(id.clone());
                return vec![Effect::Remember(id)];
            }
            Event::Retry if self.can_retry() => {
                self.phase = Phase::Loading;
                self.problem = None;
                if matches!(self.player, Player::Unread(_)) {
                    self.player = Player::Unknown;
                }
                self.installations = None;
                self.latest = None;
                return vec![Effect::Load];
            }
            Event::Cancel => return self.cancel(),
            Event::Close => return self.close(),
            Event::Listed(Ok(entries)) => {
                self.is_empty = entries.is_empty();
                let ready = entries.into_iter().filter_map(|entry| match entry {
                    Entry::Ready(installation) => Some(installation),
                    Entry::Unusable { .. } => None,
                });
                self.installations = Some(ready.collect());
                return self.settle();
            }
            Event::Listed(Err(failure)) => {
                self.problem = Some(failure);
                if self.phase == Phase::Loading {
                    self.phase = Phase::Ready;
                }
            }
            Event::Latest(latest) => {
                self.latest = Some(latest);
                return self.settle();
            }
            Event::Player(player) => {
                if matches!(self.player, Player::Unread(_)) {
                    self.problem = None;
                }
                self.player = Player::Known(player);
                return self.autoplay();
            }
            Event::NoAccounts(failure) => {
                self.problem = Some(failure.clone());
                self.player = Player::Unread(failure);
            }
            Event::AccountsChanged if !self.can_retry() => self.problem = None,
            Event::Warning(text) => {
                if self.warnings.len() < MOST_WARNINGS && !self.warnings.contains(&text) {
                    self.warnings.push(text);
                }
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
            Event::OpenCrashReport => {
                let file = self
                    .crash
                    .as_ref()
                    .and_then(|crash| crash.crash_file.clone());
                return self.open_file(file);
            }
            Event::OpenOutput => {
                let file = self.crash.as_ref().map(|crash| crash.output_file.clone());
                return self.open_file(file);
            }
            Event::NotOpened(file) => self.not_opened = Some(messages::file_not_opened(&file)),
            Event::Dismiss => self.forget_the_crash(),
            Event::Exited(verdict) => {
                if verdict.reason == Reason::Normal {
                    self.status = verdict.reason.sentence();
                } else {
                    self.crash = Some(verdict);
                }
                let mut effects = self.ready_again();
                if effects.is_empty() {
                    effects.push(Effect::OpenWindow);
                }
                return effects;
            }
            // Asked for by a control that was on its way out.
            Event::Play | Event::Choose(_) | Event::Retry | Event::AccountsChanged => {}
        }
        Vec::new()
    }

    /// Ends the loading once enough is known.
    fn settle(&mut self) -> Vec<Effect> {
        if self.phase != Phase::Loading || self.installations.is_none() {
            return Vec::new();
        }
        if self.is_empty && self.makes_first {
            match &self.latest {
                None => return Vec::new(),
                Some(Ok(version)) => {
                    self.makes_first = false;
                    return vec![Effect::MakeFirst(version.clone())];
                }
                Some(Err(_)) => {}
            }
        }
        self.phase = Phase::Ready;
        self.autoplay()
    }

    fn autoplay(&mut self) -> Vec<Effect> {
        if self.phase != Phase::Ready || !matches!(self.player, Player::Known(_)) {
            return Vec::new();
        }
        let Some(asked) = self.autoplay.take() else {
            return Vec::new();
        };
        let found = |is_it: &dyn Fn(&Installation) -> bool| {
            let mut installations = self.installations.iter().flatten();
            installations
                .find(|one| is_it(one))
                .map(|one| one.id.clone())
        };
        match found(&|one| one.id == asked).or_else(|| found(&|one| one.name == asked)) {
            Some(id) => {
                self.chosen = Some(id);
                self.play()
            }
            None => {
                self.problem = Some(Failure::plain(messages::no_such_installation(&asked)));
                Vec::new()
            }
        }
    }

    fn open_file(&mut self, file: Option<PathBuf>) -> Vec<Effect> {
        self.not_opened = None;
        file.map(Effect::OpenFile).into_iter().collect()
    }

    fn forget_the_crash(&mut self) {
        self.crash = None;
        self.not_opened = None;
    }

    fn play(&mut self) -> Vec<Effect> {
        let Some(installation) = self.chosen().cloned() else {
            return Vec::new();
        };
        self.status.clear();
        self.warnings.clear();
        self.forget_the_crash();
        match self.player() {
            Ok(profile) => {
                self.problem = None;
                self.phase = Phase::Working {
                    progress: Progress::default(),
                    stopping: false,
                };
                vec![Effect::Start {
                    installation,
                    profile,
                }]
            }
            Err(failure) => {
                self.problem = Some(failure);
                Vec::new()
            }
        }
    }

    fn player(&self) -> Result<LaunchProfile, Failure> {
        match &self.player {
            Player::Known(player) => player.clone(),
            Player::Unread(failure) => Err(failure.clone()),
            Player::Unknown => Err(Failure::plain(messages::LOADING)),
        }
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

    /// The picked one, or the first should that be gone.
    pub fn chosen(&self) -> Option<&Installation> {
        let installations = self.installations.as_deref()?;
        let place = self.chosen_row().unwrap_or_default();
        installations.get(place)
    }

    /// The picker's rows.
    pub fn rows(&self) -> Vec<Choice> {
        let installations = self.installations.iter().flatten();
        installations
            .map(|one| Choice::new(&*one.id, &*one.name, messages::what_it_plays(one)))
            .collect()
    }

    pub fn chosen_row(&self) -> Option<usize> {
        let installations = self
            .installations
            .as_deref()
            .filter(|list| !list.is_empty())?;
        let mut ids = installations.iter().map(|one| Some(&one.id));
        Some(
            ids.position(|id| id == self.chosen.as_ref())
                .unwrap_or_default(),
        )
    }

    /// The picked installation's version. Empty without one.
    /// What the picked one plays, its mod loader included.
    pub fn version(&self) -> String {
        self.chosen()
            .map(messages::what_it_plays)
            .unwrap_or_default()
    }

    pub fn picker_text(&self) -> &str {
        match self.chosen() {
            Some(installation) => &installation.name,
            None if self.phase == Phase::Loading => messages::LOADING,
            None => messages::NOTHING_TO_PLAY,
        }
    }

    /// Whether the installation can be changed.
    pub fn can_choose(&self) -> bool {
        self.phase == Phase::Ready
    }

    pub fn can_play(&self) -> bool {
        let is_known = !matches!(self.player, Player::Unknown);
        self.phase == Phase::Ready && self.chosen().is_some() && is_known
    }

    /// Whether loading once more may help.
    pub fn can_retry(&self) -> bool {
        let has_no_list =
            self.installations.is_none() || self.asks_for_first() && self.no_latest().is_some();
        let has_no_accounts = matches!(self.player, Player::Unread(_));
        self.phase == Phase::Ready && (has_no_list || has_no_accounts)
    }

    /// Nothing is on disk and nothing makes an installation by itself any more.
    pub fn asks_for_first(&self) -> bool {
        self.phase == Phase::Ready && self.is_empty
    }

    fn no_latest(&self) -> Option<&Failure> {
        self.latest.as_ref()?.as_ref().err()
    }

    pub fn is_loading(&self) -> bool {
        self.phase == Phase::Loading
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

    pub fn warnings(&self) -> &[String] {
        &self.warnings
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

    pub fn problem(&self) -> Option<Failure> {
        if self.problem.is_some() || !self.asks_for_first() {
            return self.problem.clone();
        }
        Some(match self.no_latest() {
            None => Failure::plain(messages::NO_INSTALLATIONS),
            Some(failure) => Failure {
                words: format!(
                    "{}\n{}\n{}",
                    messages::NO_INSTALLATIONS,
                    messages::LIST_FAILED,
                    failure.words
                ),
                details: failure.details.clone(),
            },
        })
    }

    /// What to say about a game that didn't end by itself.
    pub fn crash(&self) -> Option<CrashPanel<'_>> {
        let crash = self.crash.as_ref()?;
        Some(CrashPanel {
            heading: crash.reason.sentence(),
            advice: messages::after_a_crash(&crash.reason)?,
            has_report: crash.crash_file.is_some(),
            not_opened: self.not_opened.as_ref(),
        })
    }

    /// What `--autoplay` named, while it still waits for the installations.
    pub fn waiting_autoplay(&self) -> Option<&str> {
        self.autoplay.as_deref()
    }
}

/// Shown on the picture when the window comes back.
pub struct CrashPanel<'a> {
    pub heading: String,
    pub advice: &'static str,
    /// Whether there is one to open. The game's output always is.
    pub has_report: bool,
    pub not_opened: Option<&'a Failure>,
}

#[cfg(test)]
mod tests {
    use super::super::installations::tests::entries;
    use super::*;

    /// Two that can be played, by name, and one that can't.
    fn installed() -> Vec<Entry> {
        entries(&[
            ("00000001", "Old world", "1.20.1"),
            ("00000002", "Survival", "26.4.1"),
            ("00000003", "", ""),
        ])
    }

    fn screen(selected: Option<&str>, autoplay: Option<&str>) -> PlayScreen {
        PlayScreen::new(selected.map(str::to_owned), autoplay.map(str::to_owned))
    }

    fn profile() -> LaunchProfile {
        LaunchProfile::Account {
            id: "0000000a".to_owned(),
        }
    }

    fn player() -> Event {
        Event::Player(Ok(profile()))
    }

    fn ready(selected: Option<&str>) -> PlayScreen {
        let mut screen = screen(selected, None);
        assert_eq!(screen.handle(Event::Listed(Ok(installed()))), []);
        assert_eq!(screen.handle(player()), []);
        screen
    }

    fn failure() -> Failure {
        Failure {
            words: "It broke.".to_owned(),
            details: "how".to_owned(),
        }
    }

    fn latest() -> Event {
        Event::Latest(Ok("26.4.1".to_owned()))
    }

    #[test]
    fn it_shows_the_installations_without_waiting_for_the_versions() {
        let mut screen = screen(None, None);
        assert_eq!(screen.picker_text(), "Loading...");
        assert!(!screen.can_play() && !screen.can_choose());
        assert_eq!(screen.handle(Event::Play), []);

        screen.handle(Event::Listed(Ok(installed())));
        let rows = [
            Choice::new("00000001", "Old world", "1.20.1"),
            Choice::new("00000002", "Survival", "26.4.1"),
        ];
        assert_eq!(screen.rows(), rows);
        assert_eq!(
            (screen.picker_text(), &*screen.version()),
            ("Old world", "1.20.1")
        );
        // The accounts come from elsewhere, and Play has to know them.
        assert!(!screen.can_play() && screen.can_choose());
        assert_eq!(screen.handle(Event::Play), []);
        screen.handle(player());
        assert!(screen.can_play());
        assert_eq!((screen.status(), screen.problem()), (String::new(), None));
        // The versions can come late, or not at all.
        assert_eq!(screen.handle(Event::Latest(Err(failure()))), []);
        assert_eq!(screen.problem(), None);
        assert!(screen.can_play() && !screen.can_retry());
    }

    #[test]
    fn a_loader_is_named_beside_the_version_of_the_game() {
        let mut screen = screen(None, None);
        let modded = entries(&[("00000001", "Mods", "1.21.1 with Fabric 0.16.10")]);
        screen.handle(Event::Listed(Ok(modded)));
        let row = Choice::new("00000001", "Mods", "1.21.1, Fabric 0.16.10");
        assert_eq!(screen.rows(), [row]);
        assert_eq!(screen.version(), "1.21.1, Fabric 0.16.10");
    }

    #[test]
    fn the_pick_is_remembered_and_one_that_is_gone_becomes_the_first() {
        let mut screen = ready(Some("00000002"));
        assert_eq!(screen.picker_text(), "Survival");
        assert_eq!(screen.chosen_row(), Some(1));
        let effects = screen.handle(Event::Choose("00000001".to_owned()));
        assert_eq!(effects, [Effect::Remember("00000001".to_owned())]);
        assert_eq!(screen.picker_text(), "Old world");
        assert_eq!(ready(Some("99999999")).picker_text(), "Old world");

        screen.handle(Event::Listed(Ok(entries(&[(
            "00000002", "Survival", "26.4.1",
        )]))));
        assert_eq!(screen.picker_text(), "Survival");
    }

    #[test]
    fn a_first_start_makes_an_installation_of_the_latest_release_once() {
        let make = [Effect::MakeFirst("26.4.1".to_owned())];
        // Whichever comes first.
        for events in [
            [Event::Listed(Ok(vec![])), latest()],
            [latest(), Event::Listed(Ok(vec![]))],
        ] {
            let mut screen = screen(None, None);
            screen.handle(player());
            let [first, second] = events;
            assert_eq!(screen.handle(first), []);
            assert_eq!(screen.handle(second), make);
            assert_eq!(screen.picker_text(), "Loading...");
            // The form on the other page can ask for the versions too.
            assert_eq!(screen.handle(latest()), [], "it is on its way");
            let made = entries(&[("0000000a", "Minecraft 26.4.1", "26.4.1")]);
            assert_eq!(screen.handle(Event::Listed(Ok(made))), []);
            assert!(screen.can_play());
            // The player deleted it.
            assert_eq!(screen.handle(Event::Listed(Ok(vec![]))), []);
            assert!(!screen.can_play() && !screen.can_retry() && screen.asks_for_first());
            assert_eq!(screen.picker_text(), "No installations");
            assert_eq!(screen.problem().unwrap().words, "No installations yet.");
        }
    }

    #[test]
    fn a_damaged_installation_is_not_a_first_start() {
        let mut screen = screen(None, None);
        screen.handle(latest());
        assert_eq!(
            screen.handle(Event::Listed(Ok(entries(&[("1", "", "")])))),
            []
        );
        assert!(!screen.can_play() && !screen.asks_for_first());
        assert_eq!(screen.picker_text(), "No installations");
    }

    #[test]
    fn a_first_start_without_the_versions_can_be_tried_again() {
        let mut screen = screen(None, None);
        screen.handle(Event::Listed(Ok(vec![])));
        assert_eq!(screen.handle(Event::Latest(Err(failure()))), []);
        let problem = screen.problem().unwrap();
        assert_eq!(
            problem.words,
            "No installations yet.\nCouldn't load the list of versions.\nIt broke."
        );
        assert_eq!(problem.details, "how");
        assert!(screen.can_retry() && screen.asks_for_first() && !screen.can_play());

        assert_eq!(screen.handle(Event::Retry), [Effect::Load]);
        assert_eq!(screen.problem(), None);
        assert!(!screen.can_retry());
        screen.handle(Event::Listed(Ok(vec![])));
        let effects = screen.handle(latest());
        assert_eq!(effects, [Effect::MakeFirst("26.4.1".to_owned())]);
        assert_eq!(screen.handle(Event::Failed(failure())), []);
        assert_eq!(screen.problem(), Some(failure()));
        assert!(screen.asks_for_first());
    }

    #[test]
    fn installations_that_cant_be_read_can_be_tried_again() {
        let mut screen = screen(None, None);
        screen.handle(player());
        screen.handle(Event::Listed(Err(failure())));
        assert_eq!(screen.problem(), Some(failure()));
        assert!(screen.can_retry() && !screen.can_play() && !screen.asks_for_first());
        assert_eq!(screen.handle(Event::Retry), [Effect::Load]);
        screen.handle(Event::Listed(Ok(installed())));
        assert_eq!(screen.problem(), None);
        assert!(screen.can_play());
    }

    #[test]
    fn closing_an_idle_window_quits() {
        assert_eq!(ready(None).handle(Event::Close), [Effect::Quit]);
        assert_eq!(screen(None, None).handle(Event::Close), [Effect::Quit]);
    }

    #[test]
    fn without_an_account_play_starts_nothing() {
        let mut screen = ready(None);
        screen.handle(Event::Player(Err(failure())));
        assert_eq!(screen.problem(), None, "until Play is pressed");
        assert_eq!(screen.handle(Event::Play), []);
        assert_eq!(screen.problem(), Some(failure()));
        assert!(screen.can_play() && !screen.is_working() && !screen.can_retry());
        screen.handle(Event::AccountsChanged);
        assert_eq!(screen.problem(), None);

        // This one has nothing to do with the accounts.
        let mut screen = PlayScreen::new(None, None);
        screen.handle(Event::Listed(Err(failure())));
        screen.handle(Event::AccountsChanged);
        assert_eq!(screen.problem(), Some(failure()));
    }

    #[test]
    fn accounts_that_cant_be_read_can_be_tried_again() {
        let mut screen = screen(None, None);
        screen.handle(Event::Listed(Ok(installed())));
        screen.handle(Event::NoAccounts(failure()));
        assert_eq!(screen.problem(), Some(failure()));
        assert!(screen.can_retry());
        assert_eq!(screen.handle(Event::Play), []);
        assert_eq!(screen.problem(), Some(failure()));

        assert_eq!(screen.handle(Event::Retry), [Effect::Load]);
        assert!(!screen.can_retry() && !screen.can_play());
        screen.handle(Event::Listed(Ok(installed())));
        screen.handle(Event::NoAccounts(failure()));
        // Read again from the other page.
        screen.handle(player());
        assert_eq!(screen.problem(), None);
        assert!(screen.can_play() && !screen.can_retry());
    }

    mod playing {
        use prism_rust_core::launch::GameExit;

        use super::*;

        /// Of the installation at this place in the list.
        fn start(place: usize) -> [Effect; 1] {
            let Entry::Ready(installation) = installed().swap_remove(place) else {
                panic!("it can't be played");
            };
            [Effect::Start {
                installation,
                profile: profile(),
            }]
        }

        fn working() -> PlayScreen {
            let mut screen = ready(None);
            assert_eq!(screen.handle(Event::Play), start(0));
            screen
        }

        fn closed() -> Event {
            crashed(Reason::Normal, None)
        }

        fn crashed(reason: Reason, report: Option<&str>) -> Event {
            Event::Exited(Verdict {
                reason,
                exit: GameExit::Code(1),
                crash_file: report.map(PathBuf::from),
                output_file: PathBuf::from("output.log"),
            })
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
            assert_eq!(screen.handle(Event::Play), start(0));
            assert_eq!(screen.status(), "Getting ready");
        }

        #[test]
        fn the_window_goes_while_the_game_runs_and_comes_back_with_the_exit() {
            let mut screen = working();
            assert_eq!(screen.handle(Event::Started), [Effect::CloseWindow]);
            assert!(!screen.can_play());
            assert_eq!(screen.handle(closed()), [Effect::OpenWindow]);
            assert_eq!(screen.status(), "The game closed normally.");
            assert!(screen.can_play());

            assert!(screen.crash().is_none());
        }

        #[test]
        fn a_crash_stays_until_it_is_dismissed_or_play_is_pressed() {
            let mut screen = working();
            for hides_it in [Event::Dismiss, Event::Play] {
                screen.handle(Event::Started);
                let crash = crashed(Reason::OutOfMemory, Some("crash.txt"));
                assert_eq!(screen.handle(crash), [Effect::OpenWindow]);
                assert_eq!((screen.status(), screen.problem()), (String::new(), None));
                let panel = screen.crash().unwrap();
                assert_eq!(panel.heading, "The game ran out of memory.");
                assert!(
                    panel
                        .advice
                        .starts_with("Give this installation more memory")
                );
                assert!(panel.has_report && screen.can_play());
                screen.handle(hides_it);
                assert!(screen.crash().is_none());
                screen.handle(Event::Play);
            }
        }

        #[test]
        fn the_files_a_crash_left_are_opened_or_named() {
            let mut screen = working();
            assert_eq!(screen.handle(Event::OpenOutput), [], "no crash yet");
            screen.handle(Event::Started);
            screen.handle(crashed(Reason::StoppedBySystem, None));
            assert!(!screen.crash().unwrap().has_report);
            assert_eq!(screen.handle(Event::OpenCrashReport), []);

            screen.handle(Event::Play);
            screen.handle(Event::Started);
            screen.handle(crashed(Reason::OutOfMemory, Some("crash.txt")));
            let open = |file: &str| [Effect::OpenFile(PathBuf::from(file))];
            assert_eq!(screen.handle(Event::OpenCrashReport), open("crash.txt"));
            assert_eq!(screen.handle(Event::OpenOutput), open("output.log"));
            screen.handle(Event::NotOpened(PathBuf::from("output.log")));
            let not_opened = screen.crash().unwrap().not_opened.cloned().unwrap();
            assert_eq!(not_opened.words, "Couldn't open the file. It is here:");
            assert_eq!(not_opened.details, "output.log");
            screen.handle(Event::OpenCrashReport);
            assert!(screen.crash().unwrap().not_opened.is_none());
        }

        #[test]
        fn a_failure_is_shown_until_play_is_pressed_again() {
            let mut screen = working();
            assert_eq!(screen.handle(Event::Failed(failure())), []);
            assert_eq!(screen.problem(), Some(failure()));
            assert_eq!(screen.status(), "");
            assert!(screen.can_play() && !screen.can_retry());
            assert_eq!(screen.handle(Event::Play), start(0));
            assert_eq!(screen.problem(), None);
        }

        #[test]
        fn what_core_warns_of_is_there_until_the_next_start() {
            let mut screen = working();
            let warn = |screen: &mut PlayScreen, text: &str| {
                screen.handle(Event::Warning(text.to_owned()));
            };
            for text in ["Offline mode.", "Offline mode.", "Not saved.", "3", "4"] {
                warn(&mut screen, text);
            }
            assert_eq!(screen.warnings(), ["Offline mode.", "Not saved.", "3"]);
            screen.handle(Event::Started);
            screen.handle(closed());
            assert_eq!(screen.warnings().len(), 3);
            screen.handle(Event::Play);
            assert!(screen.warnings().is_empty());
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
            assert_eq!(screen.handle(closed()), [Effect::Quit]);
        }

        #[test]
        fn autoplay_presses_play_once_for_a_name_or_an_id() {
            for asked in ["Survival", "00000002"] {
                let mut screen = screen(Some("00000001"), Some(asked));
                assert_eq!(screen.waiting_autoplay(), Some(asked));
                // Whichever comes last starts it.
                let list = Event::Listed(Ok(installed()));
                let (first, last) = if asked == "Survival" {
                    (list, player())
                } else {
                    (player(), list)
                };
                assert_eq!(screen.handle(first), []);
                assert_eq!(screen.waiting_autoplay(), Some(asked));
                assert_eq!(screen.handle(last), start(1));
                assert_eq!(screen.chosen_row(), Some(1));
                assert_eq!(screen.waiting_autoplay(), None);
            }

            let mut screen = screen(None, Some("survival"));
            screen.handle(player());
            assert_eq!(screen.handle(Event::Listed(Ok(installed()))), []);
            let words = screen.problem().unwrap().words;
            assert_eq!(words, "There is no installation called survival.");
        }
    }
}
