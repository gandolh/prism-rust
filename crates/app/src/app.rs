//! The Slint side: the window, and everything that outlives it while the game runs.
//!
//! All that happens, a click or a worker's result, is a [`Message`] in one channel that
//! [`listen`] reads on the event loop's thread. Nothing here asks again and again: an idle window
//! wakes up for nothing.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use prism_rust_core::build_info::{BuildInfo, user_agent};
use prism_rust_core::endpoints::Endpoints;
use prism_rust_core::error::{Error, ErrorKind};
use prism_rust_core::launch::{LaunchProfile, PlayRequest, RunningGame, play};
use prism_rust_core::meta::manifest::VersionManifest;
use prism_rust_core::net::client::{Client, ClientOptions};
use prism_rust_core::paths::DataPaths;
use prism_rust_core::settings::Settings;
use prism_rust_core::task::JobHandle;
use slint::{
    CloseRequestResponse, ComponentHandle, Image, ModelRc, PlatformError, RenderingState,
    Rgb8Pixel, SharedPixelBuffer, SharedString, Timer, VecModel,
};
use tokio::runtime::Handle;
use tokio::sync::OnceCell;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio_util::sync::CancellationToken;

use crate::job::follow;
use crate::messages::{self, Failure};
use crate::panics::newest_log;
use crate::screens::about::PARAGRAPHS;
use crate::screens::play::{Effect, Event, PlayScreen};
use crate::screens::{PAGES, about};

/// What Slint makes of `ui/main.slint`. That code holds what our lints refuse.
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::todo)]
mod ui {
    slint::include_modules!();
}
use ui::{AboutView, MainWindow, NoticeWindow, Paint, Paragraph, PlayView};

const HERO: &[u8] = include_bytes!("../assets/hero.jpg");

#[derive(Debug, Clone)]
pub enum Message {
    Play(Event),
    Hero(SharedPixelBuffer<Rgb8Pixel>),
    OpenLink(String),
}

pub struct Setup {
    pub paths: DataPaths,
    pub endpoints: Endpoints,
    pub settings: Settings,
    pub autoplay: Option<String>,
}

/// Everything that outlives the window.
pub struct App {
    paths: DataPaths,
    endpoints: Endpoints,
    settings: RefCell<Settings>,
    screen: RefCell<PlayScreen>,
    runtime: Handle,
    messages: UnboundedSender<Message>,
    /// Made by the first worker that needs it: setting up TLS takes a while.
    client: Arc<OnceCell<Client>>,
    job: RefCell<Option<CancellationToken>>,
    window: RefCell<Option<MainWindow>>,
    windows_opened: Cell<u32>,
    broken: RefCell<Option<PlatformError>>,
}

/// Hands every message to the app, for as long as the event loop runs.
pub async fn listen(app: Rc<App>, mut messages: UnboundedReceiver<Message>) {
    while let Some(message) = messages.recv().await {
        app.receive(message);
    }
}

impl App {
    /// `messages` is the sending end of the channel that [`listen`] reads.
    pub fn new(setup: Setup, runtime: Handle, messages: UnboundedSender<Message>) -> Rc<Self> {
        let settings = setup.settings;
        let screen = PlayScreen::new(
            settings.last_version.clone(),
            settings.offline_name.clone(),
            setup.autoplay,
        );
        Rc::new(Self {
            paths: setup.paths,
            endpoints: setup.endpoints,
            settings: RefCell::new(settings),
            screen: RefCell::new(screen),
            runtime,
            messages,
            client: Arc::default(),
            job: RefCell::default(),
            window: RefCell::default(),
            windows_opened: Cell::default(),
            broken: RefCell::default(),
        })
    }

    /// Opens the first window and starts loading the versions for it.
    pub fn start(self: &Rc<Self>) -> Result<(), PlatformError> {
        self.open_window()?;
        self.load_versions();
        Ok(())
    }

    /// Why the last window couldn't be opened, if that is what ended the event loop.
    pub fn take_broken(&self) -> Option<PlatformError> {
        self.broken.take()
    }

    pub fn waiting_autoplay(&self) -> Option<String> {
        self.screen.borrow().waiting_autoplay().map(str::to_owned)
    }

    pub fn receive(self: &Rc<Self>, message: Message) {
        match message {
            Message::Play(event) => {
                let new_rows = matches!(event, Event::Listed(_) | Event::ShowSnapshots(_));
                let effects = self.screen.borrow_mut().handle(event);
                for effect in effects {
                    self.carry_out(effect);
                }
                if let Some(window) = &*self.window.borrow() {
                    if new_rows {
                        self.show_rows(window);
                    }
                    self.show(window);
                }
            }
            Message::Hero(picture) => {
                if let Some(window) = &*self.window.borrow() {
                    let view = window.global::<PlayView>();
                    view.set_hero(Image::from_rgb8(picture));
                }
            }
            Message::OpenLink(address) => {
                self.runtime.spawn_blocking(move || {
                    if let Err(err) = open::that_detached(&address) {
                        tracing::warn!("{address} couldn't be opened: {err}");
                    }
                });
            }
        }
    }

    fn carry_out(self: &Rc<Self>, effect: Effect) {
        match effect {
            Effect::LoadVersions => self.load_versions(),
            Effect::Start { version, profile } => self.start_game(version, profile),
            Effect::CancelJob => {
                if let Some(job) = &*self.job.borrow() {
                    job.cancel();
                }
            }
            Effect::CloseWindow => self.close_window(),
            Effect::OpenWindow => {
                if let Err(err) = self.open_window() {
                    self.broken.replace(Some(err));
                    quit();
                }
            }
            Effect::Quit => quit(),
        }
    }

    fn load_versions(&self) {
        let client = Arc::clone(&self.client);
        let endpoints = self.endpoints.clone();
        let paths = self.paths.clone();
        let messages = self.messages.clone();
        self.runtime.spawn(async move {
            let load = async {
                let make = || async {
                    let agent = user_agent(BuildInfo::current().ua_contact);
                    Client::new(endpoints, &agent, ClientOptions::default())
                };
                let client = client.get_or_try_init(make).await?;
                VersionManifest::load(client, &paths).await
            };
            let listed = load.await.map(Into::into).map_err(|err| {
                tracing::warn!(error = &err as &dyn std::error::Error, "no version list");
                Failure::new(&err, &newest_log(&paths.logs()))
            });
            let _ = messages.send(Message::Play(Event::Listed(listed)));
        });
    }

    fn start_game(&self, version: String, profile: LaunchProfile) {
        // The list came through it, and there is no Play without the list.
        let Some(client) = self.client.get() else {
            return;
        };
        self.remember(&version, &profile);
        let request = PlayRequest {
            // One folder for each version, the dev CLI's: a world that a newer one opened can't go back.
            game_dir: self.paths.root.join("dev-games").join(&version),
            version_id: version,
            profile,
            memory_mb: None,
        };
        let job = play(request, &self.paths, client, &self.runtime);
        self.job.replace(Some(job.cancel.clone()));
        let logs = self.paths.logs();
        self.runtime
            .spawn(watch_game(job, logs, self.messages.clone()));
    }

    fn remember(&self, version: &str, profile: &LaunchProfile) {
        let LaunchProfile::Offline { name } = profile;
        let mut settings = self.settings.borrow_mut();
        settings.last_version = Some(version.to_owned());
        settings.offline_name.clone_from(name);
        let (settings, paths) = (settings.clone(), self.paths.clone());
        self.runtime.spawn_blocking(move || {
            if let Err(err) = settings.save(&paths) {
                let err: &dyn std::error::Error = &err;
                tracing::warn!(error = err, "the version and the name weren't saved");
            }
        });
    }

    fn open_window(self: &Rc<Self>) -> Result<(), PlatformError> {
        let window = MainWindow::new()?;
        self.connect(&window);
        fill(&window);
        let view = window.global::<PlayView>();
        view.set_player(self.screen.borrow().name().into());
        self.show_rows(&window);
        self.show(&window);
        self.windows_opened.set(self.windows_opened.get() + 1);
        self.log_first_frame(&window);
        window.show()?;
        self.window.replace(Some(window));

        let messages = self.messages.clone();
        self.runtime.spawn_blocking(move || match hero() {
            Ok(picture) => {
                let _ = messages.send(Message::Hero(picture));
            }
            Err(err) => tracing::warn!("no picture on the Play screen: {err}"),
        });
        Ok(())
    }

    /// Hidden is not enough: a window and its renderer live until the component is dropped.
    fn close_window(&self) {
        if let Some(window) = self.window.take() {
            let _ = window.hide();
            drop(window);
            tracing::info!("window {} is gone", self.windows_opened.get());
        }
    }

    fn connect(&self, window: &MainWindow) {
        let sender = || {
            let messages = self.messages.clone();
            move |event: Event| {
                // Refused only when the app is ending.
                let _ = messages.send(Message::Play(event));
            }
        };
        let view = window.global::<PlayView>();
        let to = sender();
        view.on_play(move || to(Event::Play));
        let to = sender();
        view.on_cancel(move || to(Event::Cancel));
        let to = sender();
        view.on_retry(move || to(Event::Retry));
        let to = sender();
        view.on_choose(move |version| to(Event::Choose(version.into())));
        let to = sender();
        view.on_show_snapshots(move |on| to(Event::ShowSnapshots(on)));
        let to = sender();
        view.on_rename(move |name| to(Event::Rename(name.into())));
        let to = sender();
        window.window().on_close_requested(move || {
            to(Event::Close);
            CloseRequestResponse::HideWindow
        });
        let messages = self.messages.clone();
        window.global::<AboutView>().on_open_link(move |address| {
            let _ = messages.send(Message::OpenLink(address.into()));
        });
    }

    fn show_rows(&self, window: &MainWindow) {
        let screen = self.screen.borrow();
        let rows: Vec<SharedString> = screen.rows().map(Into::into).collect();
        let view = window.global::<PlayView>();
        view.set_versions(ModelRc::new(VecModel::from(rows)));
    }

    /// Slint draws again only what changed.
    fn show(&self, window: &MainWindow) {
        let screen = self.screen.borrow();
        let view = window.global::<PlayView>();
        let row = screen.chosen_row().and_then(|row| i32::try_from(row).ok());
        view.set_chosen(row.unwrap_or(-1));
        view.set_version(screen.version().into());
        view.set_picker_text(screen.picker_text().into());
        view.set_snapshots(screen.snapshots());
        view.set_can_choose(screen.can_choose());
        view.set_can_play(screen.can_play());
        view.set_can_retry(screen.can_retry());
        view.set_working(screen.is_working());
        view.set_can_cancel(screen.can_cancel());
        view.set_progress(screen.progress());
        view.set_status(screen.status().into());
        let problem = screen.problem();
        view.set_problem(problem.map_or("", |failure| &failure.words).into());
        view.set_details(problem.map_or("", |failure| &failure.details).into());
    }

    /// The GPU renderer says when it drew. The CPU one has no such notice, so there the window's
    /// background tells that a frame is being drawn, and the next turn of the event loop that it was.
    fn log_first_frame(&self, window: &MainWindow) {
        let number = self.windows_opened.get();
        let drawn = Cell::new(false);
        let notice = window.window().set_rendering_notifier(move |state, _api| {
            if matches!(state, RenderingState::AfterRendering) && !drawn.replace(true) {
                tracing::info!("window {number} drew its first frame, on the GPU");
            }
        });
        let on_the_gpu = notice.is_ok();
        let drawn = Cell::new(false);
        window.global::<Paint>().on_back(move |color| {
            if !on_the_gpu && !drawn.replace(true) {
                Timer::single_shot(Duration::ZERO, move || {
                    tracing::info!("window {number} drew its first frame, on the CPU");
                });
            }
            color
        });
    }
}

/// Follows the job, then the game it started, to the game's end.
async fn watch_game(
    job: JobHandle<RunningGame>,
    logs: PathBuf,
    messages: UnboundedSender<Message>,
) {
    let send = |event| {
        let _ = messages.send(Message::Play(event));
    };
    let game = match follow(job, |progress| send(Event::Progress(progress))).await {
        Ok(game) => game,
        Err(err) if err.kind() == ErrorKind::Cancelled => return send(Event::Stopped),
        Err(err) => return send(Event::Failed(failed(&err, &logs))),
    };
    tracing::info!("the game runs as process {}", game.pid);
    send(Event::Started);
    let exit = game.wait().await;
    tracing::info!("the game ended: {exit:?}");
    send(Event::Exited {
        exit,
        output: game.output_path,
    });
}

fn failed(err: &Error, logs: &Path) -> Failure {
    tracing::warn!(
        error = err as &dyn std::error::Error,
        "the game wasn't started"
    );
    Failure::new(err, &newest_log(logs))
}

/// What never changes while the window is open.
fn fill(window: &MainWindow) {
    window.set_name(messages::NAME.into());
    window.set_pages(texts(PAGES.map(|(name, _)| name)));
    window.set_notes(texts(PAGES.map(|(_, note)| note)));
    let view = window.global::<PlayView>();
    view.set_asks_name(cfg!(feature = "dev-offline"));
    view.set_account(messages::ACCOUNT.into());

    let about = window.global::<AboutView>();
    about.set_title(messages::version_line().into());
    let paragraphs = PARAGRAPHS.map(|about::Paragraph { text, link }| {
        let (link, address) = link.unwrap_or_default();
        Paragraph {
            text: text.into(),
            link: link.into(),
            address: address.into(),
        }
    });
    about.set_paragraphs(ModelRc::new(VecModel::from(paragraphs.to_vec())));
}

fn texts<const N: usize>(texts: [&str; N]) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(texts.map(SharedString::from).to_vec()))
}

/// The picture behind the Play screen. It takes tens of milliseconds, so a worker does it.
fn hero() -> Result<SharedPixelBuffer<Rgb8Pixel>, image::ImageError> {
    let picture = image::load_from_memory_with_format(HERO, image::ImageFormat::Jpeg)?;
    let picture = picture.into_rgb8();
    let (width, height) = picture.dimensions();
    Ok(SharedPixelBuffer::clone_from_slice(
        picture.as_raw(),
        width,
        height,
    ))
}

fn quit() {
    // It fails only when no event loop runs.
    let _ = slint::quit_event_loop();
}

/// A small window with a few sentences, for a start that can't go on. Returns when it is closed.
pub fn show_notice(text: &str, details: &str) -> Result<(), PlatformError> {
    let window = notice(text, details)?;
    window.run()
}

fn notice(text: &str, details: &str) -> Result<NoticeWindow, PlatformError> {
    let window = NoticeWindow::new()?;
    window.set_name(messages::NAME.into());
    window.set_text(text.into());
    window.set_details(details.into());
    window.on_read(quit);
    Ok(window)
}

#[cfg(test)]
mod tests;
