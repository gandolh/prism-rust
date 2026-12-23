//! The spike screen on iced. Nothing here downloads or starts anything.

#![cfg_attr(windows, windows_subsystem = "windows")]

#[path = "../../assets/common.rs"]
mod common;
mod probe;
mod view;

use std::future::Future;
use std::io;
use std::sync::Arc;

use iced::futures::stream;
use iced::task::Handle;
use iced::widget::image;
use iced::window::{self, Screenshot};
use iced::{Color, Executor, Font, Size, Subscription, Task, Theme, theme};
use tokio::runtime::{Builder, Runtime};
use tokio::sync::watch;
use tokio::task::AbortHandle;
use tokio::time::sleep;

use common::{Installation, Moment, Options};

const HERO: &[u8] = include_bytes!("../../assets/hero.jpg");
const FONT: &[u8] = include_bytes!("../../assets/NotoSans-Regular.ttf");

fn main() -> iced::Result {
    let options = Options::from_args();
    force_renderer(&options);
    iced::daemon(move || App::start(options.clone()), App::update, App::view)
        .title(|_: &App, _| common::NAME.to_owned())
        .theme(|_: &App, _| App::theme())
        .subscription(App::subscription)
        .font(FONT)
        .default_font(Font::with_name("Noto Sans"))
        .executor::<TwoWorkers>()
        .run()
}

/// iced 0.14 has no call for this. It reads a variable when it makes the first window.
#[allow(unsafe_code)]
fn force_renderer(options: &Options) {
    let backend = if options.software {
        "tiny-skia"
    } else {
        "wgpu"
    };
    // SAFETY: the first thing `main` does after reading the arguments. No other thread exists yet
    // that could read or change the environment.
    unsafe { std::env::set_var("ICED_BACKEND", backend) };
}

/// The launcher's runtime: iced's own takes a worker for every processor.
struct TwoWorkers(Runtime);

impl Executor for TwoWorkers {
    fn new() -> io::Result<Self> {
        let runtime = Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?;
        Ok(Self(runtime))
    }

    fn spawn(&self, future: impl Future<Output = ()> + Send + 'static) {
        self.0.spawn(future);
    }

    fn block_on<T>(&self, future: impl Future<Output = T>) -> T {
        self.0.block_on(future)
    }

    fn enter<R>(&self, f: impl FnOnce() -> R) -> R {
        let _guard = self.0.enter();
        f()
    }
}

#[derive(Debug, Clone)]
enum Message {
    Page(usize),
    Choice(String),
    Play,
    Cancel,
    Progress(u32),
    Finished,
    Frame,
    Measured(Arc<Moment>, Size, f32),
    TakeScreenshot,
    Screenshot(Screenshot),
    CloseWindow,
    OpenWindow,
    WindowClosed,
    Nothing,
}

/// Everything that outlives the window.
struct App {
    options: Options,
    window: window::Id,
    opened: u32,
    first_frame_drawn: bool,
    /// False while the window is closed on purpose.
    window_wanted: bool,
    hero: image::Handle,
    installations: Vec<Installation>,
    choices: Vec<String>,
    choice: String,
    page: usize,
    files: u32,
    status: String,
    job: Option<(AbortHandle, Handle)>,
}

impl App {
    fn start(options: Options) -> (Self, Task<Message>) {
        let installations = common::installations();
        let choices = installations.iter().take(common::PICKER_ENTRIES);
        let choices: Vec<String> = choices.map(|one| one.name.clone()).collect();
        let (window, open) = open_window();
        let app = Self {
            options,
            window,
            opened: 1,
            first_frame_drawn: false,
            window_wanted: true,
            hero: image::Handle::from_bytes(HERO),
            installations,
            choice: choices.first().cloned().unwrap_or_default(),
            choices,
            page: 0,
            files: 0,
            status: common::READY.to_owned(),
            job: None,
        };
        (app, open)
    }

    fn theme() -> Theme {
        let palette = theme::Palette {
            background: view::BACK,
            text: view::TEXT,
            primary: view::ACCENT,
            success: view::ACCENT,
            warning: Color::from_rgb8(0xc9, 0x9a, 0x3b),
            danger: Color::from_rgb8(0x9b, 0x3d, 0x3d),
        };
        Theme::custom("Prism Rust", palette)
    }

    fn subscription(&self) -> Subscription<Message> {
        let closed = window::close_events().map(|_| Message::WindowClosed);
        if self.first_frame_drawn {
            closed
        } else {
            // Only until the first one: listening to frames keeps the window drawing them.
            Subscription::batch([closed, window::frames().map(|_| Message::Frame)])
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Page(page) => self.page = page,
            Message::Choice(choice) => self.choice = choice,
            Message::Play => return self.play(),
            Message::Cancel => self.stop(common::CANCELLED),
            Message::Progress(files) if self.job.is_some() => self.show_progress(files),
            Message::Finished if self.job.is_some() => self.stop(common::DONE),
            Message::Frame if !self.first_frame_drawn => {
                self.first_frame_drawn = true;
                let (id, now) = (self.window, Arc::new(Moment::now()));
                return window::size(id).then(move |size| {
                    let now = now.clone();
                    window::scale_factor(id)
                        .map(move |scale| Message::Measured(now.clone(), size, scale))
                });
            }
            Message::Measured(now, size, scale) => return self.first_frame(&now, size, scale),
            Message::TakeScreenshot => {
                return window::screenshot(self.window).map(Message::Screenshot);
            }
            Message::Screenshot(image) => {
                if let Some(file) = &self.options.screenshot {
                    common::save_png(file, &image.rgba, image.size.width, image.size.height);
                }
                return self.after_screenshot();
            }
            Message::CloseWindow => {
                self.window_wanted = false;
                return window::close(self.window);
            }
            Message::WindowClosed if self.window_wanted => return iced::exit(),
            Message::WindowClosed => {
                common::log("window-closed");
                return later(common::CLOSED, Message::OpenWindow);
            }
            Message::OpenWindow => {
                let (window, open) = open_window();
                self.window = window;
                self.window_wanted = true;
                self.opened += 1;
                self.first_frame_drawn = false;
                return open;
            }
            Message::Progress(_) | Message::Finished | Message::Frame | Message::Nothing => {}
        }
        Task::none()
    }

    fn first_frame(&self, now: &Moment, size: Size, scale: f32) -> Task<Message> {
        let size = size * scale;
        let size = (size.width.round() as u32, size.height.round() as u32);
        now.log_first_frame(self.opened, probe::drawn_by(), size, scale);
        if self.opened > 1 {
            Task::none()
        } else if self.options.screenshot.is_some() {
            later(common::SETTLE, Message::TakeScreenshot)
        } else {
            self.after_screenshot()
        }
    }

    fn after_screenshot(&self) -> Task<Message> {
        if self.options.exit_after_first_frame {
            iced::exit()
        } else if let Some(after) = self.options.close_window_after {
            later(after, Message::CloseWindow)
        } else {
            Task::none()
        }
    }

    fn play(&mut self) -> Task<Message> {
        let (sender, files) = watch::channel(0);
        let job = tokio::spawn(common::job(sender)).abort_handle();
        let looks = stream::unfold(files, |mut files| async {
            sleep(common::LOOK).await;
            files.changed().await.ok()?;
            let now = *files.borrow_and_update();
            Some((now, files))
        });
        let looks = Task::run(looks, Message::Progress).chain(Task::done(Message::Finished));
        let (looks, looking) = looks.abortable();
        self.job = Some((job, looking));
        self.show_progress(0);
        looks
    }

    fn show_progress(&mut self, files: u32) {
        self.files = files;
        self.status = common::status(files);
    }

    fn stop(&mut self, status: &str) {
        if let Some((job, looking)) = self.job.take() {
            job.abort();
            looking.abort();
        }
        self.files = 0;
        self.status = status.to_owned();
    }
}

fn open_window() -> (window::Id, Task<Message>) {
    let (id, open) = window::open(window::Settings {
        size: Size::new(1280.0, 720.0),
        min_size: Some(Size::new(960.0, 600.0)),
        ..window::Settings::default()
    });
    (id, open.map(|_| Message::Nothing))
}

fn later(time: std::time::Duration, message: Message) -> Task<Message> {
    Task::perform(sleep(time), move |()| message.clone())
}

#[cfg(test)]
mod tests;
