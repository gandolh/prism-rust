//! Why a server with a loader ended while it was loading: the mod that its log names, when it names
//! one. Nothing here reads a file.

use crate::mods::ModInfo;

/// Client classes by Mojang's and Forge's names, and as Fabric and Quilt name them while they run.
const CLIENT_CLASSES: [&str; 4] = [
    "net/minecraft/client/",
    "net.minecraft.client.",
    "net/minecraft/class_",
    "net.minecraft.class_",
];
/// What a loader says when something asks a server for what only the game window has.
const WRONG_SIDE: [&str; 4] = [
    "invalid dist DEDICATED_SERVER",
    "Attempted to load class net/minecraft/client/",
    "which is not present on the dedicated server",
    "in environment type SERVER",
];
/// Around a mod's id, what comes before it.
const ID_MARKERS: [&str; 5] = [
    "ModID: ",
    "provided by '",
    "-- MOD ",
    "for mod ",
    "from mod ",
];
/// A mod that misses one of these misses the game, Java, the loader or its library, which says
/// nothing about the game window. So does one whose missing id starts like a Fabric or Quilt module.
const PLATFORM: [&str; 2] = ["minecraft", "java"];
const PLATFORM_STARTS: [&str; 3] = ["fabric", "quilt", "qsl"];

/// The mod that stopped a server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrashCause {
    pub mod_name: String,
    /// Its file in `mods/`.
    pub file: String,
    pub pattern: Pattern,
}

/// What in the log gave the mod away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pattern {
    /// The loader refused something that is only for the game window.
    WrongSide,
    /// A class of the game window isn't there.
    ClientClass,
    /// The mod requires one that isn't there for a server.
    Requirement,
    ClientEntrypoint,
    Mixin,
}

const PATTERNS: [Pattern; 5] = [
    Pattern::WrongSide,
    Pattern::ClientClass,
    Pattern::Requirement,
    Pattern::ClientEntrypoint,
    Pattern::Mixin,
];

/// How a server with a loader ended while it was loading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadCrash {
    Named(CrashCause),
    /// The log doesn't say which mod it was.
    Unnamed,
}

impl LoadCrash {
    /// The one copy of these words, for the app and the dev CLI.
    pub fn sentence(&self) -> String {
        match self {
            Self::Named(CrashCause { mod_name, file, .. }) => {
                format!("{mod_name} ({file}) is made for the game window, not for a server.")
            }
            Self::Unnamed => {
                "The server stopped while loading mods, and the log doesn't say which \
                              one. Its last lines are below."
                    .to_owned()
            }
        }
    }
}

/// The mod that the server's last lines or its crash report blame, of those that are switched on.
/// The first pattern that names one wins.
pub fn explain_crash(lines: &[String], crash_report: &str, mods: &[ModInfo]) -> Option<CrashCause> {
    let report: Vec<&str> = crash_report.lines().collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let mods: Vec<&ModInfo> = mods.iter().filter(|one| one.enabled).collect();
    let entries: Vec<&[&str]> = entries(&lines)
        .chain(entries(&report))
        // A warning is something the server went on from.
        .filter(|entry| !entry.first().is_some_and(|line| line.contains("/WARN]")))
        .collect();
    PATTERNS.into_iter().find_map(|pattern| {
        entries.iter().find_map(|entry| {
            let mut found = entry.iter().enumerate();
            found.find_map(|(place, line)| {
                let one = if is_in(pattern, line) {
                    blamed(pattern, entry, place, &mods)?
                } else {
                    return None;
                };
                Some(CrashCause {
                    mod_name: one.name.clone(),
                    file: one.file_name.clone(),
                    pattern,
                })
            })
        })
    })
}

/// One message of the log with the lines of its stack trace, or one part of a crash report.
fn entries<'a, 'b>(lines: &'a [&'b str]) -> impl Iterator<Item = &'a [&'b str]> {
    let starts = |line: &str| {
        ["[", "-- ", "Exception in thread"]
            .iter()
            .any(|start| line.starts_with(start))
    };
    lines.chunk_by(move |_, next| !starts(next))
}

fn is_in(pattern: Pattern, line: &str) -> bool {
    let has = |all: &[&str]| all.iter().any(|one| line.contains(one));
    match pattern {
        Pattern::WrongSide => has(&WRONG_SIDE),
        Pattern::ClientClass => {
            has(&["ClassNotFoundException", "NoClassDefFoundError"]) && has(&CLIENT_CLASSES)
        }
        Pattern::Requirement => {
            line.contains(" requires ")
                && has(&[
                    "which is missing!",
                    "which is disabled for this environment",
                ])
        }
        Pattern::ClientEntrypoint => line.contains("Could not execute entrypoint stage 'client'"),
        Pattern::Mixin => {
            has(&["Mixin apply failed", "Mixin apply for mod "])
                || (line.contains("Mixin [") && line.contains("FAILED during APPLY"))
        }
    }
}

fn blamed<'a>(
    pattern: Pattern,
    entry: &[&str],
    place: usize,
    mods: &[&'a ModInfo],
) -> Option<&'a ModInfo> {
    let line = entry.get(place)?;
    match pattern {
        Pattern::Requirement => requirer(line, mods),
        Pattern::ClientEntrypoint | Pattern::Mixin => named_in(line, mods),
        // The line itself names no mod as a rule: what the message says about one comes next, and
        // then the jars in its stack trace, those nearest to the fault first.
        Pattern::WrongSide | Pattern::ClientClass => named_in(line, mods)
            .or_else(|| entry.iter().find_map(|other| by_id(other, mods)))
            .or_else(|| {
                let (before, after) = entry.split_at(place);
                let mut near = after.iter().chain(before.iter().rev());
                near.find_map(|other| by_file(other, mods))
            }),
    }
}

fn named_in<'a>(line: &str, mods: &[&'a ModInfo]) -> Option<&'a ModInfo> {
    by_id(line, mods).or_else(|| by_file(line, mods))
}

fn with_id<'a>(id: &str, mods: &[&'a ModInfo]) -> Option<&'a ModInfo> {
    let mut all = mods.iter();
    all.find(|one| one.mod_id.as_deref() == Some(id)).copied()
}

fn by_id<'a>(line: &str, mods: &[&'a ModInfo]) -> Option<&'a ModInfo> {
    ID_MARKERS.iter().find_map(|marker| {
        let (_, rest) = line.split_once(marker)?;
        let is_of_an_id = |letter: char| letter.is_ascii_alphanumeric() || "_-".contains(letter);
        let id = rest.split(|letter| !is_of_an_id(letter)).next()?;
        with_id(id, mods)
    })
}

/// The mod whose file the line names. Of two names that fit, the longer one.
fn by_file<'a>(line: &str, mods: &[&'a ModInfo]) -> Option<&'a ModInfo> {
    let is_of_a_name = |letter: char| letter.is_alphanumeric() || "_-+.".contains(letter);
    let names = |one: &&&ModInfo| {
        line.match_indices(&one.file_name).any(|(place, name)| {
            let before = line[..place].chars().next_back();
            let after = line[place + name.len()..].chars().next();
            !before.is_some_and(is_of_a_name) && !after.is_some_and(char::is_alphanumeric)
        })
    };
    let fitting = mods.iter().filter(names);
    fitting.max_by_key(|one| one.file_name.len()).copied()
}

/// Of `Mod 'A' (a) 1.0 requires any version of b, which is missing!`, and of Quilt's line with the
/// name alone, the mod that requires.
fn requirer<'a>(line: &str, mods: &[&'a ModInfo]) -> Option<&'a ModInfo> {
    let (before, after) = line.split_once(" requires ")?;
    let (_, needed) = after.rsplit_once(" of ")?;
    let needed = needed.split(',').next()?.trim();
    // Quilt may name the group in front.
    let needed = needed.rsplit(':').next()?;
    let is_platform = PLATFORM.contains(&needed)
        || PLATFORM_STARTS
            .iter()
            .any(|start| needed.starts_with(start));
    if is_platform {
        return None;
    }
    if let Some((_, rest)) = before.rsplit_once("' (") {
        return with_id(rest.split(')').next()?, mods);
    }
    let name = before.rsplit_once("]: ").map_or(before, |(_, name)| name);
    let name = name.trim().trim_start_matches("- ");
    let name = name.trim_end_matches(" transitively");
    mods.iter().find(|one| one.name == name).copied()
}

#[cfg(test)]
mod tests;
