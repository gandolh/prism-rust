//! The app's own sentences. The words for a failure are core's `Error::sentence()`.

use std::error::Error as _;
use std::path::Path;

use prism_rust_core::auth::chain::Step;
use prism_rust_core::auth::{Kind, XboxRefusal};
use prism_rust_core::error::{Error, ErrorKind};
use prism_rust_core::installation::{Installation, Unusable};
use prism_rust_core::launch::crash::Reason;
use prism_rust_core::loader::{LoaderKind, LoaderVersion};
use prism_rust_core::modplatform::modrinth::{
    Checked, InstallPlan, NotUpdated, PlannedMod, PresentMod, Update, Updated, VersionType,
};
use prism_rust_core::mods::Question;
use prism_rust_core::server::Server;
use prism_rust_core::task::{Progress, Stage};
use tokio::task::JoinError;

pub const NAME: &str = "Prism Rust";
pub const LOADING_VERSIONS: &str = "Loading versions...";
pub const NO_VERSIONS: &str = "No versions";
/// The choice of a game without a mod loader.
pub const NO_LOADER: &str = "None";
/// Beside a loader in its picker, which can't be picked then.
pub const NOT_FOR_THIS_VERSION: &str = "not for this version";
/// Under Forge in the form, with a link to that page.
pub const FORGE_IS_FREE: &str = "Forge is free and funded by its download page.";
pub const SUPPORT_FORGE: &str = "Support Forge";
pub const LOADING: &str = "Loading...";
pub const NO_INSTALLATIONS: &str = "No installations yet.";
pub const NOTHING_TO_PLAY: &str = "No installations";
pub const NO_NAME: &str = "Give the installation a name.";
pub const OLDER_VERSION: &str = "Worlds opened in a newer version may not load in an older one. \
    Back up your worlds first.";
pub const LITTLE_LEFT: &str = "This leaves little memory for the rest of the computer. The game may \
    stutter, or the system may stop it.";
/// An installation's memory when it has no size of its own, and the settings' when they have none.
pub const USE_THE_DEFAULT: &str = "Use the default";
pub const AUTOMATIC: &str = "Automatic";
pub const LIST_FAILED: &str = "Couldn't load the list of versions.";
pub const NO_ACCOUNTS: &str = "No accounts yet.";
pub const NOT_SIGNED_IN: &str = "Not signed in";
pub const MICROSOFT: &str = "Microsoft";
pub const OFFLINE: &str = "Offline";
pub const OWNS_GAME: &str = "Owns Minecraft";
pub const OWNS_NO_GAME: &str = "Doesn't own Minecraft";
pub const SIGN_IN_AGAIN: &str = "Sign in again";
pub const IN_YOUR_BROWSER: &str = "Sign in with Microsoft in your browser.";
pub const NO_CODE_YET: &str = "Asking Microsoft for a code.";
pub const SIGN_IN_CANCELLED: &str = "Sign-in was cancelled.";
pub const SECOND_COPY: &str = "While the game runs, Prism Rust waits out of sight and comes back when \
    you close the game.";
const PANIC: &str = "Prism Rust hit a bug and stopped that task.\n\
    A report was saved in the logs folder.";

/// What the player reads when something failed, and what they copy when they report it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub words: String,
    /// Empty when there is nothing more to say.
    pub details: String,
}

impl Failure {
    pub fn plain(words: impl Into<String>) -> Self {
        Self {
            words: words.into(),
            details: String::new(),
        }
    }

    /// `log` is the launcher's log file.
    pub fn new(err: &Error, log: &Path) -> Self {
        let words = if is_panic(err) { PANIC } else { err.sentence() };
        Self {
            words: words.to_owned(),
            details: details(err, log),
        }
    }

    /// Of a change core refused. Without a cause, its sentence is all there is to know.
    pub fn refused(err: &Error, log: &Path) -> Self {
        let is_a_rule = matches!(err.kind(), ErrorKind::Invalid | ErrorKind::Unsupported);
        if is_a_rule && err.source().is_none() {
            Self::plain(err.sentence())
        } else {
            Self::new(err, log)
        }
    }
}

/// The error, every cause of it, and where the log is.
pub fn details(err: &Error, log: &Path) -> String {
    format!("{}\n\nLog: {}", causes(err), log.display())
}

fn causes(err: &Error) -> String {
    let mut causes = err.to_string();
    let mut cause = err.source();
    while let Some(next) = cause {
        causes.push_str(&format!("\n{next}"));
        cause = next.source();
    }
    causes
}

fn is_panic(err: &Error) -> bool {
    err.source()
        .and_then(|cause| cause.downcast_ref::<JoinError>())
        .is_some_and(JoinError::is_panic)
}

/// "Downloading the game: 1,234 / 3,912 files", or the stage alone when it counts nothing.
pub fn working(progress: Progress) -> String {
    let stage = match progress.stage {
        Stage::Preparing => "Getting ready",
        Stage::Verifying => "Checking files",
        Stage::Downloading => "Downloading",
        Stage::DownloadingGame => "Downloading the game",
        Stage::DownloadingJava => "Downloading Java",
        Stage::InstallingLoader(name) => &format!("Installing {name}"),
        Stage::PreparingLoader(name) => &format!("Preparing {name}"),
        Stage::Starting => "Starting the game",
    };
    if progress.files_total == 0 {
        return stage.to_owned();
    }
    let done = grouped(progress.files_done);
    format!("{stage}: {done} / {} files", grouped(progress.files_total))
}

/// 4096 as "4 GB". A size that is no whole number of them stays in MB.
pub fn size(megabytes: u32) -> String {
    if megabytes.is_multiple_of(1024) {
        format!("{} GB", megabytes / 1024)
    } else {
        format!("{} MB", grouped(megabytes.into()))
    }
}

pub fn about_installation(installation: &Installation) -> String {
    let memory = installation
        .memory_mb
        .map_or("default memory".to_owned(), size);
    format!("Version {}, {memory}", what_it_plays(installation))
}

/// "1.21.1, Fabric 0.16.10", or the version of the game alone.
pub fn what_it_plays(installation: &Installation) -> String {
    plays(installation.minecraft(), installation.loader())
}

pub fn plays(game: &str, loader: Option<(LoaderKind, &str)>) -> String {
    match loader {
        Some((kind, version)) => format!("{game}, {} {version}", kind.name()),
        None => game.to_owned(),
    }
}

/// Beside a loader's version in its picker.
pub fn about_loader_version(version: &LoaderVersion, is_recommended: bool) -> &'static str {
    match (is_recommended, version.is_beta()) {
        (true, true) => "recommended, beta",
        (true, false) => "recommended",
        (false, true) => "beta",
        (false, false) => "",
    }
}

/// Why an installation can't be played, and what is left to do with it.
pub fn unusable(why: Unusable) -> (&'static str, &'static str) {
    (why.sentence(), "Open its folder or delete it.")
}

pub fn delete_question(name: &str) -> String {
    format!(
        "Delete {name}? Its worlds, mods and settings are deleted with it. This can't be undone."
    )
}

pub fn remove_question(name: &str) -> String {
    format!("Remove {name} from Prism Rust? You can add it again later.")
}

pub fn enter_the_code(page: &str) -> String {
    format!("Open {page} and enter this code:")
}

/// What a sign-in is doing once Microsoft's own part is over.
pub fn signing_in(step: Step) -> &'static str {
    match step {
        Step::Xbox => "Checking your Xbox profile",
        Step::Ownership => "Checking you own Minecraft",
        Step::PlayerName => "Getting your player name",
    }
}

/// Why there was no sign-in, and what to do. `general` is the same failure in core's own terms.
pub fn no_sign_in(kind: Kind, general: ErrorKind) -> String {
    let (what, then) = match kind {
        Kind::NotAvailable | Kind::AppNotRegistered => {
            ("Sign-in isn't available in this build.", "")
        }
        Kind::AppNotApproved => (
            "Mojang hasn't approved this build of Prism Rust for sign-in yet.",
            "Use a build that can sign in.",
        ),
        Kind::Cancelled => (SIGN_IN_CANCELLED, ""),
        Kind::Declined => ("Sign-in was declined.", ""),
        Kind::CodeExpired => ("The code expired.", "Start again."),
        Kind::NoListener => (
            "This computer can't wait for the browser's answer.",
            "Use a code instead.",
        ),
        Kind::Xbox { refusal, code } => return no_xbox(refusal, code),
        Kind::NotOwned => (
            "This Microsoft account doesn't own Minecraft: Java Edition.",
            "Sign in with the account that bought it.",
        ),
        Kind::NoProfileName => (
            "This account has no Minecraft player name yet.",
            "Pick one at minecraft.net, then add the account again.",
        ),
        Kind::RateLimited => (
            "Microsoft is getting too many sign-in requests.",
            "Wait a minute and try again.",
        ),
        Kind::SignInAgain => ("Your sign-in has expired.", "Sign in again."),
        Kind::ServiceDown => (
            "Microsoft's sign-in service isn't answering.",
            "Try again later.",
        ),
        // A wrong clock is one of these too, and has words of its own.
        Kind::Offline => (general.sentence(), ""),
        Kind::Protocol => (
            "Microsoft's sign-in answered in a way Prism Rust doesn't understand.",
            "Start again. If it keeps happening, copy the details when you report it.",
        ),
    };
    in_two_lines(what, then)
}

fn no_xbox(refusal: XboxRefusal, code: u64) -> String {
    let (what, then) = match refusal {
        XboxRefusal::Banned => ("This account is banned from Xbox, so it can't sign in.", ""),
        XboxRefusal::ParentalControls => (
            "A parent's settings block online play for this account.",
            "Ask a parent to allow it in Microsoft Family.",
        ),
        XboxRefusal::NoXboxProfile => (
            "This account has no Xbox profile yet.",
            "Sign in once at xbox.com, then try again.",
        ),
        XboxRefusal::TermsNotAccepted => (
            "This account hasn't accepted Xbox's terms.",
            "Accept them at xbox.com, then try again.",
        ),
        XboxRefusal::CountryNotSupported => {
            ("Xbox Live isn't offered in this account's country.", "")
        }
        XboxRefusal::ProofOfAge | XboxRefusal::ProofOfAgeOrPlaytime => (
            "This account needs age verification.",
            "Follow the steps Microsoft shows at xbox.com.",
        ),
        XboxRefusal::ChildWithoutFamily => (
            "This child account isn't in a Microsoft family.",
            "An adult adds it in Microsoft Family, then try again.",
        ),
        XboxRefusal::InvalidRequest | XboxRefusal::Other => {
            let what = format!("Xbox refused the sign-in (code {code}).");
            return in_two_lines(&what, "Try again later.");
        }
    };
    in_two_lines(what, then)
}

fn in_two_lines(what: &str, then: &str) -> String {
    if then.is_empty() {
        what.to_owned()
    } else {
        format!("{what}\n{then}")
    }
}

/// `--autoplay` with a name that isn't there.
pub fn no_such_installation(asked: &str) -> String {
    format!("There is no installation called {asked}.")
}

/// The path is the details, for the player to copy.
pub fn folder_not_opened(folder: &Path) -> Failure {
    Failure {
        words: "Couldn't open the folder. It is here:".to_owned(),
        details: folder.display().to_string(),
    }
}

pub fn file_not_opened(file: &Path) -> Failure {
    Failure {
        words: "Couldn't open the file. It is here:".to_owned(),
        details: file.display().to_string(),
    }
}

/// What to do after such an end. `None` when it was the player's own.
pub fn after_a_crash(reason: &Reason) -> Option<&'static str> {
    Some(match reason {
        Reason::Normal => return None,
        Reason::OutOfMemory => {
            "Give this installation more memory in Installations, or remove some mods."
        }
        Reason::MemoryTooLarge => "Lower this installation's memory and try again.",
        Reason::StoppedBySystem => "Close other programs, or lower this installation's memory.",
        Reason::ModCrashed { .. } => "Remove or update it, then try again.",
        Reason::JavaCrashed {
            graphics_driver: true,
        } => "Update your graphics driver, then try again.",
        Reason::JavaCrashed {
            graphics_driver: false,
        } => "Try again. If it keeps happening, open the crash report.",
        Reason::GameCrashed { has_mods: true } => {
            "A mod may be the cause: remove the last one you added and try again."
        }
        Reason::GameCrashed { has_mods: false } => {
            "Open the crash report to see why, then try again."
        }
    })
}

pub const NO_MODS: &str = "No mods yet. Add one from a file.";
pub const MODS_NEED_A_LOADER: &str = "This installation has no loader, so mods won't load. Edit it to \
    add Fabric or Quilt.";
pub const CLOSE_MINECRAFT: &str = "Close Minecraft first: mods can't change while it runs.";
pub const NO_PICKER: &str = "Prism Rust can't open a file picker here. Use Open mods folder and copy \
    the file in.";

pub fn remove_mod_question(name: &str, file: &str) -> String {
    format!("Remove {name}? The file {file} is deleted.")
}

/// Why this file of the mods folder, or the one to add, couldn't be used.
pub fn mod_failure(err: &Error, file: &str, log: &Path) -> Failure {
    let mut failure = Failure::new(err, log);
    match err.kind() {
        ErrorKind::GameRunning => failure.words = CLOSE_MINECRAFT.to_owned(),
        ErrorKind::FileInUse => {
            failure.words = format!(
                "Windows or an antivirus is holding {file}. Close Minecraft and try again."
            );
        }
        // Their sentence is all there is to know.
        ErrorKind::Invalid | ErrorKind::Unsupported => failure.details.clear(),
        _ => {}
    }
    failure
}

pub const ADD_A_LOADER: &str = "Add a loader to this installation to use mods.";
pub const SEARCHING: &str = "Searching Modrinth";
pub const NO_MODRINTH: &str = "Can't reach Modrinth. Check your connection and try again.";
pub const LOOKING_UP: &str = "Looking up what it needs";
pub const NOT_INSTALLED: &str = "Not installed";
pub const NEWEST_VERSION: &str = "Newest version";
pub const OTHER_VERSIONS: &str = "Other versions";

/// `target` is the game and the loader, as core says them.
pub fn mods_for(target: &str, is_searching: bool) -> String {
    let now = if is_searching { " (searching)" } else { "" };
    format!("Mods for {target}{now}")
}

pub fn no_mods_match(text: &str, target: &str) -> String {
    if text.is_empty() {
        format!("Modrinth has no mods for {target}.")
    } else {
        format!("No mods match \"{text}\" for {target}.")
    }
}

/// Under a mod's title: "by Someone, 1,234 downloads".
pub fn credits(author: &str, downloads: u64) -> String {
    let word = if downloads == 1 {
        "download"
    } else {
        "downloads"
    };
    format!("by {author}, {} {word}", grouped(downloads))
}

/// Empty for a finished version.
pub fn unfinished(kind: VersionType) -> &'static str {
    match kind {
        VersionType::Release => "",
        VersionType::Beta => "beta",
        VersionType::Alpha => "alpha",
    }
}

/// "Downloading 2 of 3 mods".
pub fn installing(progress: Progress) -> String {
    let Progress {
        stage,
        files_done,
        files_total,
        ..
    } = progress;
    match (stage, files_total) {
        (Stage::Downloading, 1) => "Downloading 1 mod".to_owned(),
        (Stage::Downloading, 2..) => {
            let now = files_total.min(files_done + 1);
            format!("Downloading {now} of {files_total} mods")
        }
        _ => "Getting ready".to_owned(),
    }
}

pub fn installing_mod(title: &str, progress: Progress) -> String {
    format!("Installing {title}. {}.", installing(progress))
}

/// What an install does, line by line, for the player to agree to.
pub fn install_question(plan: &InstallPlan) -> String {
    let title = &plan.title;
    let line = |one: &PlannedMod| {
        let number = &one.version.version_number;
        let title = &one.title;
        match unfinished(one.version.version_type) {
            "" => format!("{title} {number}"),
            kind => format!("{title} {number} ({kind})"),
        }
    };
    let mut paragraphs = Vec::new();
    match &plan.add[..] {
        [] => paragraphs.push(format!("Switch on {title}?")),
        [only] if plan.switch_on.is_empty() => {
            let size = file_size(only.size);
            paragraphs.push(format!("Install {}? It is {size}.", line(only)));
        }
        [first, ..] => {
            paragraphs.push(format!("Install {} and what it needs?", line(first)));
            let lines = plan
                .add
                .iter()
                .map(|one| format!("{}, {}", line(one), file_size(one.size)));
            paragraphs.push(lines.collect::<Vec<_>>().join("\n"));
        }
    }
    let titles = |mods: &[PresentMod]| {
        let titles: Vec<&str> = mods.iter().map(|one| &*one.title).collect();
        titles.join(", ")
    };
    let mut rest = Vec::new();
    if !plan.already_there.is_empty() {
        rest.push(format!(
            "Already installed: {}",
            titles(&plan.already_there)
        ));
    }
    if !plan.switch_on.is_empty() && !plan.add.is_empty() {
        rest.push(format!("Will be switched on: {}", titles(&plan.switch_on)));
    }
    if !rest.is_empty() {
        paragraphs.push(rest.join("\n"));
    }
    paragraphs.join("\n\n")
}

/// As the system's file manager counts, in thousands: "1.4 MB", "38 KB".
fn file_size(bytes: u64) -> String {
    if bytes < 1_000_000 {
        format!("{} KB", bytes.div_ceil(1000))
    } else {
        let tenths = (bytes + 50_000) / 100_000;
        format!("{}.{} MB", grouped(tenths / 10), tenths % 10)
    }
}

/// Why something wasn't found on Modrinth or wasn't installed.
pub fn modrinth_failure(err: &Error, log: &Path) -> Failure {
    let mut failure = Failure::refused(err, log);
    match err.kind() {
        ErrorKind::Offline => failure.words = NO_MODRINTH.to_owned(),
        ErrorKind::GameRunning => failure.words = CLOSE_MINECRAFT.to_owned(),
        _ => {}
    }
    failure
}

pub const CHECKING: &str = "Checking for updates";
const FROM_A_PACK: &str =
    "If this installation came from a modpack, updating its mods can break it.";

/// "12 updates found. 30 mods aren't from Modrinth, so they can't be checked."
pub fn updates_found(checked: &Checked) -> String {
    let found = match checked.updates.len() {
        // Nothing is known about any of them.
        0 if checked.known == 0 && checked.unknown > 0 => String::new(),
        0 => "Everything is up to date. ".to_owned(),
        1 => "1 update found. ".to_owned(),
        more => format!("{more} updates found. "),
    };
    let rest = match checked.unknown {
        0 => String::new(),
        1 => "1 mod isn't from Modrinth, so it can't be checked.".to_owned(),
        more => format!("{more} mods aren't from Modrinth, so they can't be checked."),
    };
    format!("{found}{rest}").trim_end().to_owned()
}

/// In a mod's row, in place of its version: "0.5.8 → 0.6.1".
pub fn from_to(update: &Update) -> String {
    format!("{} → {}", update.from_version, update.to_version())
}

/// What an update does, line by line, for the player to agree to.
pub fn update_question(updates: &[Update], is_all: bool) -> String {
    let line = |one: &Update| format!("{} {}", one.mod_name, from_to(one));
    let mut paragraphs = match updates {
        [only] => vec![format!("Update {}?", line(only))],
        _ => {
            let lines: Vec<String> = updates.iter().map(line).collect();
            vec![format!("Update {} mods?", updates.len()), lines.join("\n")]
        }
    };
    // Two updates may need the same one.
    let named = |names: &mut dyn Iterator<Item = String>| {
        let mut all: Vec<String> = Vec::new();
        for name in names {
            if !all.contains(&name) {
                all.push(name);
            }
        }
        all.join(", ")
    };
    let new = updates.iter().flat_map(|one| &one.new_deps);
    let new = named(&mut new.map(|new| format!("{} {}", new.title, new.version.version_number)));
    let off = updates.iter().flat_map(|one| &one.switch_on);
    let off = named(&mut off.map(|off| off.title.clone()));
    let mut rest = Vec::new();
    if !new.is_empty() {
        rest.push(format!("Will be added: {new}"));
    }
    if !off.is_empty() {
        rest.push(format!("Will be switched on: {off}"));
    }
    if !rest.is_empty() {
        paragraphs.push(rest.join("\n"));
    }
    if is_all {
        paragraphs.push(FROM_A_PACK.to_owned());
    }
    paragraphs.join("\n\n")
}

/// "Updating 3 of 12 mods".
pub fn updating(progress: Progress) -> String {
    match progress.files_total {
        0 => "Getting ready".to_owned(),
        1 => "Updating 1 mod".to_owned(),
        total => {
            let now = total.min(progress.files_done + 1);
            format!("Updating {now} of {total} mods")
        }
    }
}

/// What an update came to: how many mods have their new version, and why others don't.
pub fn updated(done: &Updated, log: &Path) -> (String, Option<Failure>) {
    let count = match done.updated.len() {
        0 => String::new(),
        1 => "Updated 1 mod.".to_owned(),
        more => format!("Updated {more} mods."),
    };
    // A cancel is what the player asked for.
    let stopped = done.stopped.as_ref();
    let stopped = stopped.filter(|err| err.kind() != ErrorKind::Cancelled);
    let mut reasons: Vec<String> = done.failed.iter().map(not_updated).collect();
    reasons.extend(stopped.map(|err| modrinth_failure(err, log).words));
    if reasons.is_empty() {
        return (count, None);
    }
    let between = if reasons.len() == 1 { " " } else { "\n" };
    if !count.is_empty() {
        reasons.insert(0, count);
    }
    let errors = done.failed.iter().map(|one| &one.error).chain(stopped);
    // The others' sentence is all there is to know.
    let is_a_rule = |err: &Error| matches!(err.kind(), ErrorKind::Invalid | ErrorKind::Unsupported);
    let causes: Vec<String> = errors.filter(|err| !is_a_rule(err)).map(causes).collect();
    let details = match &causes[..] {
        [] => String::new(),
        causes => format!("{}\n\nLog: {}", causes.join("\n"), log.display()),
    };
    let words = reasons.join(between);
    (String::new(), Some(Failure { words, details }))
}

fn not_updated(one: &NotUpdated) -> String {
    let name = &one.mod_name;
    match one.error.kind() {
        ErrorKind::Corrupted => {
            format!("Modrinth sent a damaged file for {name}. The old version is still in place.")
        }
        ErrorKind::FileInUse => format!(
            "{name} couldn't be updated: its file is in use. Close Minecraft and try again."
        ),
        _ => format!("{name} couldn't be updated. {}", one.error.sentence()),
    }
}

/// The row of the filter that leaves nothing out.
pub const ANY_GAME: &str = "Any version";
pub const GETTING_PACK: &str = "Getting the modpack";
pub const NO_PACK_VERSION: &str =
    "This modpack has no version for a Minecraft that Prism Rust plays.";
pub const NO_PACK_PICKER: &str = "Prism Rust can't open a file picker here. Find the modpack on \
    Modrinth instead.";

/// "Minecraft 1.21.1 with Fabric or Quilt". A pack that says no loader has none.
pub fn pack_plays_on(game: &str, loaders: &[&str]) -> String {
    match loaders {
        [] => format!("Minecraft {game}"),
        [others @ .., last] if !others.is_empty() => {
            format!("Minecraft {game} with {} or {last}", others.join(", "))
        }
        _ => format!("Minecraft {game} with {}", loaders.concat()),
    }
}

pub fn no_packs_match(text: &str, game: Option<&str>) -> String {
    let target = game.map_or_else(String::new, |game| format!(" for Minecraft {game}"));
    if text.is_empty() {
        format!("Modrinth has no modpacks{target}.")
    } else {
        format!("No modpacks match \"{text}\"{target}.")
    }
}

/// "Downloading mods (12 of 140)", then the files that the pack itself holds.
pub fn installing_pack(progress: Progress) -> String {
    let total = progress.files_total;
    match (progress.stage, total) {
        (Stage::Downloading, 1..) => {
            let now = total.min(progress.files_done + 1);
            format!("Downloading mods ({} of {})", grouped(now), grouped(total))
        }
        (Stage::Preparing, 1..) => "Copying the modpack's files".to_owned(),
        _ => "Getting ready".to_owned(),
    }
}

pub fn pack_at_work(title: &str, what: &str) -> String {
    format!("Installing {title}. {what}.")
}

pub fn pack_installed(name: &str) -> String {
    format!("{name} is installed. Press Play to start it.")
}

pub fn choose_files(name: &str) -> String {
    format!("{name} has optional files. Switch on the ones you want.")
}

/// An optional file, by its place in the mods folder or else in the game's.
pub fn optional_file(path: &str, size: u64) -> String {
    let name = path.strip_prefix("mods/").unwrap_or(path);
    format!("{name}, {}", file_size(size))
}

/// 1234567 as "1,234,567".
fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// The two answers to what is said of a mod that stopped a server.
pub const SWITCH_IT_OFF: &str = "Switch it off";
pub const LEAVE_IT: &str = "Leave it";

pub const NO_SERVERS: &str =
    "No servers yet. Make one, and friends on your network can play on it.";
pub const NO_SERVER_NAME: &str = "Give the server a name.";
pub const NEW_SERVER: &str = "My server";
/// Under the tabs of the form for a new server.
pub const FROM_INSTALLATION: &str = "The server gets the installation's version, its loader and the \
    mods that may run on a server. The installation stays as it is.";
pub const FROM_PACK: &str =
    "The server gets the files that a Modrinth modpack (.mrpack) has for one.";
pub const PICK_AN_INSTALLATION: &str = "Pick an installation";
pub const NO_FILE: &str = "No file chosen";
pub const READING_PACK: &str = "Reading the modpack";
pub const NO_SERVER_PACK_PICKER: &str = "Prism Rust can't open a file picker here. Add the modpack in \
    Installations, then make the server from that installation.";
pub const NO_SERVER_MOD_PICKER: &str = "Prism Rust can't open a file picker here. Use Open folder on \
    the server's page and copy the file into mods.";
pub const STOP_BEFORE_MODS: &str = "Stop the server before changing its mods.";
pub const STOP_BEFORE_DELETE: &str = "Stop the server before deleting it.";
pub const STOP_BEFORE_CHANGES: &str = "Stop the server before changing its settings.";
/// For a server that lets everybody in under any name.
pub const ONLINE_MODE_OFF: &str = "Anyone who can reach this computer can join under any name, \
    including yours as an operator. Only use this to test.";
pub const SERVER_CHECKS_ACCOUNTS: &str = "This server checks accounts. Turn off online mode to join \
    with the offline profile.";
/// The command has a line of its own: a line may break after its slash.
pub const JOIN_NOTE: &str = "While you play, add friends in the game's chat with\n/whitelist add \
    <name>: you're the server's operator.";
pub const WINDOWS_FIREWALL: &str = "Windows may ask whether Java can use the network. Tick Private \
    networks and press Allow. If you press Cancel, friends see Connection timed out while you can \
    still join from this computer.";
pub const NO_HOME_NETWORK: &str =
    "This computer isn't on a home network, so friends can't join yet.";
/// Core's words, for a server that hasn't run since the launcher started.
pub const NO_COMMANDS_NOW: &str = "The server isn't running, so it can't take commands.";
pub const PVP_SENT: &str = "The server was told. Its console has the answer.";

pub const NOBODY_LISTED: &str = "Nobody is on the whitelist yet. Add a friend by name.";
pub const NO_OPERATORS: &str = "This server has no operators yet.";
pub const NOBODY_BANNED: &str = "Nobody is banned.";
pub const NOBODY_ONLINE: &str = "Nobody is online.";
pub const START_TO_SEE: &str = "Start the server to see who is online.";
/// Under a name that is on another list than the banned players'.
pub const BANNED_TOO: &str = "Banned, so this player can't join";

/// Under an operator who may use fewer commands than the others.
pub fn operator_level(level: u64) -> String {
    format!("Operator (level {level})")
}

pub fn players_online(count: u32, most: u32) -> String {
    format!("{count} of {most} players online.")
}

/// What a server that starts, or is being made, is doing.
pub fn server_working(progress: Progress) -> String {
    match progress.stage {
        Stage::Starting => "Starting the server".to_owned(),
        _ => working(progress),
    }
}

/// A server's memory when nobody picked a size.
pub fn server_memory(has_loader: bool) -> &'static str {
    if has_loader {
        "4 GB (default)"
    } else {
        "2 GB (default)"
    }
}

pub fn about_server(server: &Server) -> String {
    let plays = plays(server.minecraft(), server.loader());
    format!("Version {plays}, port {}", server.port)
}

/// For a file that the installation or the modpack has and the new server doesn't.
pub fn left_out(file: &str, why: &str) -> String {
    format!("{file} was left out. {why}.")
}

/// Core asks it about an installation.
pub fn server_mod_question(question: &Question) -> String {
    let sentence = question.sentence();
    sentence.replacen("his installation", "his server", 1)
}

/// For a server with a loader, which takes nobody with another one.
pub fn join_needs(loader: &str, version: &str, game: &str) -> String {
    format!(
        "Join needs an installation with {loader} {version} for Minecraft {game}. The one this server \
         came from works."
    )
}

pub fn delete_server_question(name: &str) -> String {
    format!("Delete {name}? Its worlds are deleted too.")
}

pub fn port_question(taken: u16, free: u16) -> String {
    format!("Port {taken} is already in use. Use {free} instead?")
}

pub fn no_installation_for(version: &str) -> String {
    format!("No installation plays Minecraft {version}, which this server runs.")
}

pub fn make_installation(version: &str) -> String {
    format!("Make an installation for {version}")
}

/// One address, or every one that may be it.
pub fn friends_join_with(addresses: &[String]) -> String {
    format!(
        "Friends on your network join with {}.",
        addresses.join(" or ")
    )
}

pub fn linux_firewall(port: u16) -> String {
    format!("If a firewall (ufw or firewalld) is on, open port {port} so friends can join.")
}

/// The version and what kind of build it is: the line `--version` prints, and About's.
pub fn version_line() -> String {
    let build = if cfg!(feature = "dev-offline") {
        " (dev build)"
    } else {
        ""
    };
    format!("{NAME} {}{build}", env!("CARGO_PKG_VERSION"))
}

#[cfg(test)]
mod tests {
    use std::io;

    use prism_rust_core::modplatform::modrinth::Updating;

    use super::*;
    use crate::screens::mods::tests::update;

    fn at(stage: Stage, files_done: u64, files_total: u64) -> String {
        working(Progress {
            stage,
            files_done,
            files_total,
            ..Progress::default()
        })
    }

    #[test]
    fn a_stage_has_its_words_and_counts_its_files() {
        assert_eq!(
            at(Stage::DownloadingGame, 1234, 3912),
            "Downloading the game: 1,234 / 3,912 files"
        );
        assert_eq!(at(Stage::Preparing, 0, 0), "Getting ready");
        assert_eq!(
            at(Stage::Verifying, 7, 100),
            "Checking files: 7 / 100 files"
        );
        assert_eq!(at(Stage::Downloading, 0, 1), "Downloading: 0 / 1 files");
        assert_eq!(at(Stage::DownloadingJava, 0, 0), "Downloading Java");
        assert_eq!(
            at(Stage::InstallingLoader("Fabric"), 0, 0),
            "Installing Fabric"
        );
        assert_eq!(at(Stage::PreparingLoader("Forge"), 0, 0), "Preparing Forge");
        assert_eq!(at(Stage::Starting, 0, 0), "Starting the game");
    }

    #[test]
    fn thousands_are_grouped() {
        let numbers = [0, 999, 1000, 100_000, 1_234_567];
        assert_eq!(
            numbers.map(grouped),
            ["0", "999", "1,000", "100,000", "1,234,567"]
        );
    }

    #[test]
    fn a_size_is_in_gigabytes_when_it_is_whole() {
        assert_eq!([1024, 4096, 16_384].map(size), ["1 GB", "4 GB", "16 GB"]);
        assert_eq!(
            [64, 3000, 1025].map(size),
            ["64 MB", "3,000 MB", "1,025 MB"]
        );
    }

    #[test]
    fn details_name_every_cause_and_the_log() {
        let cause =
            Error::new(ErrorKind::Other, "26.4.1.json").with_source(io::Error::other("cut"));
        let err = Error::new(ErrorKind::Corrupted, "reading the version").with_source(cause);
        let failure = Failure::new(&err, Path::new("logs/prism-rust.log"));
        assert_eq!(failure.words, ErrorKind::Corrupted.sentence());
        assert_eq!(
            failure.details,
            "reading the version\n26.4.1.json\ncut\n\nLog: logs/prism-rust.log"
        );
    }

    #[test]
    fn a_mod_that_cant_be_changed_says_which_and_what_to_do() {
        let words = |kind| mod_failure(&Error::new(kind, "why"), "sodium.jar", Path::new("log"));
        assert_eq!(
            words(ErrorKind::FileInUse).words,
            "Windows or an antivirus is holding sodium.jar. Close Minecraft and try again."
        );
        assert_eq!(
            words(ErrorKind::GameRunning).words,
            "Close Minecraft first: mods can't change while it runs."
        );
        assert_eq!(words(ErrorKind::Invalid), Failure::plain("why"));
        let full = words(ErrorKind::DiskFull);
        assert_eq!(full.words, ErrorKind::DiskFull.sentence());
        assert_eq!(full.details, "why\n\nLog: log");
    }

    /// What happened, then what to do, in the words the player reads.
    #[test]
    fn every_end_but_a_normal_one_says_what_to_do() {
        let words = |reason: Reason| match after_a_crash(&reason) {
            Some(advice) => format!("{} {advice}", reason.sentence()),
            None => reason.sentence(),
        };
        let mods = vec!["Lamps & Lights".to_owned(), "Wires".to_owned()];
        for (reason, expected) in [
            (Reason::Normal, "The game closed normally."),
            (
                Reason::OutOfMemory,
                "The game ran out of memory. Give this installation more memory in Installations, \
                 or remove some mods.",
            ),
            (
                Reason::MemoryTooLarge,
                "The computer couldn't give the game the memory it asked for. Lower this \
                 installation's memory and try again.",
            ),
            (
                Reason::StoppedBySystem,
                "The system stopped the game, most often because the computer ran out of memory. \
                 Close other programs, or lower this installation's memory.",
            ),
            (
                Reason::ModCrashed { mods },
                "A mod crashed the game: Lamps & Lights, Wires. Remove or update it, then try again.",
            ),
            (
                Reason::JavaCrashed {
                    graphics_driver: true,
                },
                "Java crashed inside the graphics driver. Update your graphics driver, then try \
                 again.",
            ),
            (
                Reason::JavaCrashed {
                    graphics_driver: false,
                },
                "Java itself crashed. Try again. If it keeps happening, open the crash report.",
            ),
            (
                Reason::GameCrashed { has_mods: true },
                "The game crashed. A mod may be the cause: remove the last one you added and try \
                 again.",
            ),
            (
                Reason::GameCrashed { has_mods: false },
                "The game crashed. Open the crash report to see why, then try again.",
            ),
        ] {
            assert_eq!(words(reason), expected);
        }
    }

    #[test]
    fn a_check_says_what_it_found_and_what_it_couldnt_check() {
        let line = |updates: usize, known, unknown| {
            let updates = vec![update("a.jar", &[]); updates];
            updates_found(&Checked {
                updates,
                known,
                unknown,
            })
        };
        let rest = "30 mods aren't from Modrinth, so they can't be checked.";
        assert_eq!(line(12, 40, 30), format!("12 updates found. {rest}"));
        assert_eq!(
            line(1, 1, 1),
            "1 update found. 1 mod isn't from Modrinth, so it can't be checked."
        );
        assert_eq!(line(0, 5, 0), "Everything is up to date.");
        assert_eq!(line(0, 5, 30), format!("Everything is up to date. {rest}"));
        assert_eq!(line(0, 0, 30), rest, "nobody knows about these");
    }

    #[test]
    fn an_update_is_agreed_to_with_everything_it_does() {
        let mut both = [
            update("a.jar", &["Library", "Glass"]),
            update("b.jar", &["Library"]),
        ];
        let title = "Oil".to_owned();
        let file_name = "oil.jar.disabled".to_owned();
        both[1].switch_on = vec![PresentMod { title, file_name }];
        assert_eq!(
            update_question(&both, true),
            "Update 2 mods?\n\n\
             Sodium 0.5.8 → 0.6.1\nSodium 0.5.8 → 0.6.1\n\n\
             Will be added: Library 3, Glass 3\nWill be switched on: Oil\n\n\
             If this installation came from a modpack, updating its mods can break it."
        );
        let one = [update("a.jar", &[])];
        assert_eq!(update_question(&one, false), "Update Sodium 0.5.8 → 0.6.1?");
    }

    #[test]
    fn an_update_counts_its_mods() {
        let line = |files_done, files_total| {
            updating(Progress {
                files_done,
                files_total,
                ..Progress::default()
            })
        };
        assert_eq!(line(2, 12), "Updating 3 of 12 mods");
        assert_eq!(line(12, 12), "Updating 12 of 12 mods");
        assert_eq!(line(0, 1), "Updating 1 mod");
        assert_eq!(line(0, 0), "Getting ready");
    }

    #[test]
    fn an_updates_end_counts_what_went_in_and_says_why_the_rest_didnt() {
        let log = Path::new("prism-rust.log");
        let done = |updated: usize, failed: &[ErrorKind], stopped: Option<ErrorKind>| {
            let file = || "a.jar".to_owned();
            let failed = failed.iter().map(|kind| NotUpdated {
                file: file(),
                mod_name: "Sodium".to_owned(),
                error: Error::new(*kind, "why"),
            });
            Updated {
                updated: vec![
                    Updating {
                        old: file(),
                        new: file()
                    };
                    updated
                ],
                failed: failed.collect(),
                added: Vec::new(),
                stopped: stopped.map(|kind| Error::new(kind, "why")),
            }
        };
        assert_eq!(
            super::updated(&done(11, &[], None), log),
            ("Updated 11 mods.".to_owned(), None)
        );
        let cancelled = done(1, &[], Some(ErrorKind::Cancelled));
        assert_eq!(
            super::updated(&cancelled, log),
            ("Updated 1 mod.".to_owned(), None)
        );

        let failure = |done: Updated| {
            let (said, failure) = super::updated(&done, log);
            assert_eq!(said, "", "it is all in one place");
            failure.unwrap()
        };
        let in_use = failure(done(11, &[ErrorKind::FileInUse], None));
        assert_eq!(
            in_use.words,
            "Updated 11 mods. Sodium couldn't be updated: its file is in use. Close Minecraft and try \
             again."
        );
        assert_eq!(in_use.details, "why\n\nLog: prism-rust.log");
        let both = failure(done(0, &[ErrorKind::Corrupted, ErrorKind::Invalid], None));
        assert_eq!(
            both.words,
            "Modrinth sent a damaged file for Sodium. The old version is still in place.\n\
             Sodium couldn't be updated. why"
        );
        let lost = failure(done(2, &[], Some(ErrorKind::Offline)));
        assert_eq!(
            lost.words,
            "Updated 2 mods. Can't reach Modrinth. Check your connection and try again."
        );
    }
}
