//! What both sketches share, so that only the toolkit differs between them: the flags, the log
//! lines, the made-up data and the fake job.

use std::ffi::OsString;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::sync::watch;
use tokio::time::interval;

pub const NAME: &str = "Prism Rust";
pub const PAGES: [&str; 6] = [
    "Play",
    "Installations",
    "Mods",
    "Servers",
    "Accounts",
    "Settings",
];
pub const PLAYER: &str = "Player";
pub const SCRIPTS: &str = "Ăîșț · Привет";
pub const READY: &str = "Ready to play";
pub const CANCELLED: &str = "Cancelled";
pub const DONE: &str = "All files are here";

/// Between the first frame and the screenshot: a toolkit may draw the first frame without the
/// picture, while that is still being decoded.
pub const SETTLE: Duration = Duration::from_secs(1);

/// How long the window stays closed under `--close-window-after`.
pub const CLOSED: Duration = Duration::from_secs(30);

/// A little over a fifteenth of a second between two looks at the job's progress.
pub const LOOK: Duration = Duration::from_millis(67);

const FILES: u32 = 3_912;
const UPDATES: u32 = 4_000;
const BETWEEN_UPDATES: Duration = Duration::from_millis(5);

const USAGE: &str = "\
Flags:
  --renderer gpu|software      the renderer to force (gpu)
  --exit-after-first-frame     quit once the first frame is logged
  --screenshot <file>          save the window as a PNG after the first frame
  --close-window-after <secs>  close the window that long after the first frame, stay 30 s without
                               one, then open a new one";

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub software: bool,
    pub exit_after_first_frame: bool,
    pub screenshot: Option<PathBuf>,
    pub close_window_after: Option<Duration>,
}

impl Options {
    /// The program's own arguments. A wrong one ends it with the usage and exit code 2.
    pub fn from_args() -> Self {
        Self::parse(std::env::args_os().skip(1)).unwrap_or_else(|problem| {
            eprintln!("{problem}\n{USAGE}");
            std::process::exit(2);
        })
    }

    fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Self, String> {
        let mut options = Self::default();
        while let Some(flag) = args.next() {
            let flag = flag.to_string_lossy().into_owned();
            let mut value = || args.next().ok_or(format!("{flag} needs a value"));
            match flag.as_str() {
                "--exit-after-first-frame" => options.exit_after_first_frame = true,
                "--screenshot" => options.screenshot = Some(value()?.into()),
                "--renderer" => {
                    options.software = match value()?.to_str() {
                        Some("gpu") => false,
                        Some("software") => true,
                        _ => return Err("--renderer takes gpu or software".to_owned()),
                    }
                }
                "--close-window-after" => {
                    let secs = value()?.to_str().and_then(|secs| secs.parse().ok());
                    let secs = secs.ok_or("--close-window-after takes seconds")?;
                    options.close_window_after = Some(Duration::from_secs(secs));
                }
                _ => return Err(format!("unknown flag {flag}")),
            }
        }
        Ok(options)
    }
}

/// One line on standard output, which the measuring reads. Nobody may be listening.
pub fn log(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}").and_then(|()| out.flush());
}

/// When a frame came, taken before anything else happens: the start is measured by it.
#[derive(Debug)]
pub struct Moment {
    unix_ms: u128,
    since_start: Option<Duration>,
}

impl Moment {
    pub fn now() -> Self {
        let since_epoch = SystemTime::now().duration_since(UNIX_EPOCH);
        Self {
            unix_ms: since_epoch.unwrap_or_default().as_millis(),
            since_start: since_start(),
        }
    }

    pub fn log_first_frame(&self, window: u32, renderer: &str, size: (u32, u32), scale: f32) {
        let since_start = self.since_start.map(|time| time.as_millis().to_string());
        log(&format!(
            "first-frame window={window} renderer={renderer} width={} height={} scale={scale} \
             unix_ms={} since_start_ms={}",
            size.0,
            size.1,
            self.unix_ms,
            since_start.as_deref().unwrap_or("unknown")
        ));
    }
}

/// Linux tells how long ago this process was made, to a hundredth of a second, on a clock nobody
/// sets. Elsewhere whoever started the program knows when.
fn since_start() -> Option<Duration> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    // The name, in brackets, may hold spaces. The start time is the 20th field after it.
    let ticks: f64 = stat
        .rsplit_once(')')?
        .1
        .split_whitespace()
        .nth(19)?
        .parse()
        .ok()?;
    let uptime = std::fs::read_to_string("/proc/uptime").ok()?;
    let uptime: f64 = uptime.split_whitespace().next()?.parse().ok()?;
    Duration::try_from_secs_f64(uptime - ticks / 100.0).ok()
}

pub fn save_png(file: &Path, rgba: &[u8], width: u32, height: u32) {
    let save = || -> Result<(), Box<dyn std::error::Error>> {
        let mut png = png::Encoder::new(BufWriter::new(File::create(file)?), width, height);
        png.set_color(png::ColorType::Rgba);
        png.set_depth(png::BitDepth::Eight);
        let mut writer = png.write_header()?;
        writer.write_image_data(rgba)?;
        writer.finish()?;
        Ok(())
    };
    match save() {
        Ok(()) => log(&format!("screenshot saved width={width} height={height}")),
        Err(problem) => log(&format!("screenshot failed: {problem}")),
    }
}

pub struct Installation {
    pub name: String,
    pub version: &'static str,
    pub loader: &'static str,
    /// The colour behind the first letter of its name.
    pub color: [u8; 3],
}

/// Forty rows. The picker shows the first thirty.
pub fn installations() -> Vec<Installation> {
    const NAMES: [&str; 10] = [
        "Survival with friends",
        "Create and cogs",
        "Skyblock",
        "Building world",
        "Old redstone tests",
        "Vanilla",
        "Farming valley",
        "Dungeons",
        "Speedruns",
        "Snapshot playground",
    ];
    const VERSIONS: [&str; 4] = ["1.21.4", "1.20.1", "1.12.2", "1.7.10"];
    const LOADERS: [&str; 4] = ["Fabric", "NeoForge", "Forge", "Vanilla"];
    const COLORS: [[u8; 3]; 5] = [
        [0x3f, 0x7d, 0x58],
        [0x8a, 0x5a, 0x2b],
        [0x3a, 0x6e, 0xa5],
        [0x7a, 0x4a, 0x8c],
        [0x9b, 0x3d, 0x3d],
    ];
    (0..40)
        .map(|row| Installation {
            name: format!("{} {}", NAMES[row % NAMES.len()], row + 1),
            version: VERSIONS[row % VERSIONS.len()],
            loader: LOADERS[(row / 2) % LOADERS.len()],
            color: COLORS[row % COLORS.len()],
        })
        .collect()
}

pub const PICKER_ENTRIES: usize = 30;

/// The fake download: 20 seconds long, 200 updates a second, whoever is looking.
pub async fn job(files: watch::Sender<u32>) {
    let mut tick = interval(BETWEEN_UPDATES);
    for update in 1..=UPDATES {
        tick.tick().await;
        if files.send(update * FILES / UPDATES).is_err() {
            return;
        }
    }
}

pub fn status(files: u32) -> String {
    format!(
        "Downloading assets {} / {}",
        thousands(files),
        thousands(FILES)
    )
}

/// From 0 to 1.
pub fn fraction(files: u32) -> f32 {
    files as f32 / FILES as f32
}

fn thousands(number: u32) -> String {
    match number {
        0..1_000 => number.to_string(),
        _ => format!("{},{:03}", number / 1_000, number % 1_000),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_status_line_reads_like_the_page() {
        assert_eq!(status(1_234), "Downloading assets 1,234 / 3,912");
        assert_eq!(status(1_004), "Downloading assets 1,004 / 3,912");
        assert_eq!(status(56), "Downloading assets 56 / 3,912");
    }

    #[test]
    fn flags_are_read_and_a_wrong_one_is_refused() {
        let parse = |line: &str| Options::parse(line.split_whitespace().map(OsString::from));
        let options = parse("--renderer software --close-window-after 5 --screenshot a.png");
        let options = options.expect("they are all right");
        assert!(options.software);
        assert!(!options.exit_after_first_frame);
        assert_eq!(options.close_window_after, Some(Duration::from_secs(5)));
        assert_eq!(options.screenshot, Some(PathBuf::from("a.png")));
        assert!(parse("--renderer cpu").is_err());
        assert!(parse("--screenshot").is_err());
        assert!(parse("--fast").is_err());
    }

    #[test]
    fn the_job_takes_twenty_seconds_and_ends_with_every_file() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()
            .expect("a runtime");
        runtime.block_on(async {
            let (files, seen) = watch::channel(0);
            let start = tokio::time::Instant::now();
            job(files).await;
            assert_eq!(start.elapsed().as_millis(), 19_995);
            assert_eq!(*seen.borrow(), 3_912);
        });
    }
}
