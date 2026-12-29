//! Why the game crashed, from what it left behind: its exit, its crash report, Java's own report
//! (`hs_err_pid<pid>.log`) and what it printed.

use std::fs::{self, File};
use std::io::{self, Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::GameExit;
use super::mask::Mask;
use crate::error::Error;

/// A file's time can lag behind the clock.
const LAG: Duration = Duration::from_secs(2);
/// Read from the end of each file.
const MOST_READ: u64 = 2 * 1024 * 1024;
/// Linux and macOS: the end nobody can refuse, which the system uses when memory runs out.
const KILLED: GameExit = GameExit::Signal(9);
/// Beside the game's output. The next one replaces it.
const COPY: &str = "launcher-crash.log";

/// How the game ended, in the terms a player can act on, and the files worth opening.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    pub reason: Reason,
    pub exit: GameExit,
    /// The game's crash report or Java's, when this start left one. It is a copy when the player's
    /// sign-in was in it.
    pub crash_file: Option<PathBuf>,
    /// What the game printed.
    pub output_file: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// The player closed the game.
    Normal,
    OutOfMemory,
    /// Java couldn't get as much as it was told to take.
    MemoryTooLarge,
    /// Most often because the computer ran out of memory.
    StoppedBySystem,
    JavaCrashed {
        graphics_driver: bool,
    },
    /// The names of the mods the crash report suspects.
    ModCrashed {
        mods: Vec<String>,
    },
    GameCrashed {
        has_mods: bool,
    },
}

impl Reason {
    /// What happened, without what to do. The one copy of these words, for the app and the dev CLI.
    pub fn sentence(&self) -> String {
        match self {
            Self::Normal => "The game closed normally.",
            Self::OutOfMemory => "The game ran out of memory.",
            Self::MemoryTooLarge => "The computer couldn't give the game the memory it asked for.",
            Self::StoppedBySystem => {
                "The system stopped the game, most often because the computer ran out of memory."
            }
            Self::JavaCrashed {
                graphics_driver: true,
            } => "Java crashed inside the graphics driver.",
            Self::JavaCrashed {
                graphics_driver: false,
            } => "Java itself crashed.",
            Self::ModCrashed { mods } => {
                return format!("A mod crashed the game: {}.", mods.join(", "));
            }
            Self::GameCrashed { .. } => "The game crashed.",
        }
        .to_owned()
    }
}

/// Looks at the files that are not older than the start. The first rule that fits gives the reason.
/// Blocks.
pub fn diagnose(
    game_folder: &Path,
    started_at: SystemTime,
    exit: GameExit,
    output_file: PathBuf,
    mask: &Mask,
) -> Verdict {
    let since = started_at.checked_sub(LAG).unwrap_or(started_at);
    let report = newest(&game_folder.join("crash-reports"), "crash-", ".txt", since);
    let java_report = newest(game_folder, "hs_err_pid", ".log", since);
    let reason = if exit.is_normal() && report.is_none() {
        Reason::Normal
    } else {
        reason(
            exit,
            &text_of(Some(&output_file)),
            &text_of(report.as_deref()),
            java_report.as_deref().map(|file| text_of(Some(file))),
            || has_mods(game_folder),
        )
    };
    let crash_file = match reason {
        Reason::Normal => None,
        Reason::JavaCrashed { .. } => java_report,
        _ => report.or(java_report),
    };
    let copy = output_file.with_file_name(COPY);
    let crash_file = crash_file.and_then(|file| without_sign_in(file, copy, mask));
    Verdict {
        reason,
        exit,
        crash_file,
        output_file,
    }
}

/// `file` itself when it holds nothing to hide, or else `copy`, written without it. `None` when that
/// fails: a file that may hold the token is never the one to open.
fn without_sign_in(file: PathBuf, copy: PathBuf, mask: &Mask) -> Option<PathBuf> {
    let masked = fs::read(&file)
        .map_err(|err| Error::io(&file, err))
        .and_then(|bytes| {
            let text = String::from_utf8_lossy(&bytes);
            let masked = mask.apply(&text);
            if masked == text {
                return Ok(false);
            }
            fs::write(&copy, masked).map_err(|err| Error::io(&copy, err))?;
            Ok(true)
        });
    match masked {
        Ok(is_copy) => Some(if is_copy { copy } else { file }),
        Err(err) => {
            tracing::warn!(
                error = &err as &dyn std::error::Error,
                "the crash report isn't offered, since it may hold the player's sign-in"
            );
            None
        }
    }
}

/// `report` is empty without one; `java_report` is `None`.
fn reason(
    exit: GameExit,
    output: &str,
    report: &str,
    java_report: Option<String>,
    has_mods: impl FnOnce() -> bool,
) -> Reason {
    let java_text = java_report.as_deref().unwrap_or_default();
    let ran_out = [output, report, java_text]
        .iter()
        .any(|text| text.contains("java.lang.OutOfMemoryError"));
    if ran_out || opens_with_no_memory(java_text) {
        return Reason::OutOfMemory;
    }
    let refusals = [
        "Could not reserve enough space for",
        "Invalid maximum heap size",
    ];
    if refusals.iter().any(|words| output.contains(words)) {
        return Reason::MemoryTooLarge;
    }
    if exit == KILLED {
        return Reason::StoppedBySystem;
    }
    if java_report.is_some() {
        return Reason::JavaCrashed {
            graphics_driver: is_in_a_graphics_driver(java_text),
        };
    }
    let mods = suspected_mods(report);
    if !mods.is_empty() {
        return Reason::ModCrashed { mods };
    }
    Reason::GameCrashed {
        has_mods: has_mods(),
    }
}

/// Java's report starts with what happened, after a line or two of its own.
fn opens_with_no_memory(java_report: &str) -> bool {
    let words = "There is insufficient memory for the Java Runtime Environment";
    java_report.lines().take(5).any(|line| line.contains(words))
}

/// `# Problematic frame:`, then `# C  [nvoglv64.dll+0x9d1f2c]`: a module and a place in it. A frame of
/// Java code has an address in the brackets, so a class with a driver's name isn't taken for one.
fn is_in_a_graphics_driver(java_report: &str) -> bool {
    let Some(start) = java_report.find("Problematic frame:") else {
        return false;
    };
    let mut frame = java_report[start..].lines().take(2);
    let module = frame.find_map(|line| line.split_once('[')?.1.split(['+', ']']).next());
    let module = module.unwrap_or_default().to_lowercase();
    let drivers = [
        "atio6axx",
        "atig6",
        "amdxc",
        "nvoglv",
        "libnvidia",
        "radeonsi",
        "iris",
    ];
    drivers.iter().any(|driver| module.contains(driver))
        || module.contains("ig") && module.contains("icd")
}

/// Forge writes `Suspected Mod: ` or `Suspected Mods: ` and under it a line for each,
/// `<tab>Name (id), Version: 1.0`, with its details one tab deeper; or `Suspected Mods: NONE`. NeoForge
/// names no suspects, but a mod that fails to load gets a section of its own there and in Forge:
/// `-- Mod loading issue for: <id> --`, or `-- MOD <id> --` before.
fn suspected_mods(report: &str) -> Vec<String> {
    let mut mods: Vec<String> = Vec::new();
    let mut add = |name: &str| {
        let name = name.split(" (").next().unwrap_or(name).trim();
        if !name.is_empty() && name != "NONE" && !mods.iter().any(|one| one == name) {
            mods.push(name.to_owned());
        }
    };
    let mut in_the_list = false;
    for line in report.lines() {
        let listed = line
            .strip_prefix("Suspected Mod: ")
            .or_else(|| line.strip_prefix("Suspected Mods: "));
        if let Some(on_the_line) = listed {
            in_the_list = true;
            on_the_line.split(", ").for_each(&mut add);
        } else if in_the_list && (line.is_empty() || line.starts_with('\t')) {
            if let Some(name) = line
                .strip_prefix('\t')
                .filter(|line| !line.starts_with('\t'))
            {
                add(name);
            }
        } else {
            in_the_list = false;
            let section = line
                .strip_prefix("-- ")
                .and_then(|line| line.strip_suffix(" --"));
            let id = section.and_then(|title| {
                title
                    .strip_prefix("Mod loading issue for: ")
                    .or_else(|| title.strip_prefix("MOD "))
            });
            id.into_iter().for_each(&mut add);
        }
    }
    mods
}

/// The last one written of the files with such a name, unless it is older than `since`.
fn newest(folder: &Path, start: &str, end: &str, since: SystemTime) -> Option<PathBuf> {
    let files = fs::read_dir(folder).ok()?.flatten().filter_map(|file| {
        let name = file.file_name().into_string().ok()?;
        let written = file.metadata().ok()?.modified().ok()?;
        let fits = name.starts_with(start) && name.ends_with(end) && written >= since;
        fits.then(|| (written, file.path()))
    });
    files.max().map(|(_, path)| path)
}

/// Empty for a file that isn't there or can't be read: the reason comes from the others then.
fn text_of(file: Option<&Path>) -> String {
    let read = |file: &Path| -> io::Result<Vec<u8>> {
        let mut file = File::open(file)?;
        let length = file.metadata()?.len();
        file.seek(SeekFrom::Start(length.saturating_sub(MOST_READ)))?;
        let mut bytes = Vec::new();
        file.take(MOST_READ).read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    let bytes = file.map(read).and_then(Result::ok).unwrap_or_default();
    // Windows ends lines with more.
    String::from_utf8_lossy(&bytes).replace("\r\n", "\n")
}

fn has_mods(game_folder: &Path) -> bool {
    let files = fs::read_dir(game_folder.join("mods"));
    files.is_ok_and(|files| {
        files.flatten().any(|file| {
            let path = file.path();
            path.extension()
                .is_some_and(|end| end.eq_ignore_ascii_case("jar"))
        })
    })
}

#[cfg(test)]
mod tests;
