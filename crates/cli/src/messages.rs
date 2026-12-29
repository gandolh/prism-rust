//! The dev CLI's own sentences. The words for a failure are core's `Error::sentence()`.

use prism_rust_core::error::Error;
use prism_rust_core::loader::LoaderKind;
use prism_rust_core::loader::forge::Installed;
use prism_rust_core::paths::PathWarning;
use prism_rust_core::server::players::{Change, PlayerLists, Response};
use prism_rust_core::server::{EULA_LINK, Ended};
use prism_rust_core::settings::SettingsWarning;

pub fn path_warning(warning: PathWarning) -> String {
    match warning {
        PathWarning::LongPath { chars } => format!(
            "The data folder's path is long ({chars} characters). \
             Java and some mods fail with long paths; a shorter folder is safer."
        ),
        PathWarning::ExclamationMark => "The data folder's path contains '!'. \
             Java can fail to start the game from such a folder; pick a folder without '!'."
            .to_owned(),
    }
}

pub fn settings_warning(warning: SettingsWarning) -> &'static str {
    match warning {
        SettingsWarning::BrokenFileKept => {
            "settings.toml couldn't be read, so default settings are used. \
             The old file was kept as settings.toml.broken."
        }
        SettingsWarning::NewerVersion => {
            "settings.toml was saved by a newer Prism Rust; changes won't be saved."
        }
    }
}

/// For an installation in which no mod runs.
pub const ADD_A_LOADER: &str = "Add a loader to this installation to use mods.";

pub const NO_UPDATES: &str = "Everything is up to date.";

/// Before every mod is updated: nothing says which ones a pack brought.
pub const FROM_A_PACK: &str =
    "If this installation came from a modpack, updating its mods can break it.";

pub fn no_pack_version(slug: &str) -> String {
    format!("{slug} has no version for a Minecraft that Prism Rust plays.")
}

/// For a server that lets everybody in under any name.
pub const ONLINE_MODE_OFF: &str = "Anyone who can reach this computer can join under any name, \
     including yours as an operator. Only use this to test.";

pub const NO_HOME_NETWORK: &str = "This computer isn't on a home network.";

pub fn eula_link() -> String {
    format!("Mojang's EULA: {EULA_LINK}")
}

pub fn eula_next(id: &str) -> String {
    format!(
        "Before the first start, read Mojang's EULA ({EULA_LINK}). \
         If you accept it, run: server accept-eula {id}"
    )
}

/// Above a server's mods, when Modrinth couldn't be asked about them.
pub fn by_the_mods_alone(err: &Error) -> String {
    format!(
        "{} What follows is what the mods say of themselves.",
        err.sentence()
    )
}

pub fn server_ended(ended: &Ended) -> String {
    let what = ended.reason.sentence();
    match &ended.crash_report {
        Some(report) => format!("{what} Crash report: {}", report.display()),
        None => what.to_owned(),
    }
}

/// One line for each list.
pub fn players(lists: &PlayerLists) -> String {
    let joined = |names: Vec<String>| match &names[..] {
        [] => "nobody".to_owned(),
        names => names.join(", "),
    };
    let operators = lists.operators.iter().map(|one| match one.level {
        4 => one.name.clone(),
        level => format!("{} (level {level})", one.name),
    });
    let banned = lists.banned.iter().map(|one| match &*one.reason {
        "" => one.name.clone(),
        reason => format!("{} ({reason})", one.name),
    });
    format!(
        "Only listed players can join: {}\nWhitelist: {}\nOperators: {}\nBanned: {}\n",
        if lists.only_listed { "yes" } else { "no" },
        joined(lists.whitelist.clone()),
        joined(operators.collect()),
        joined(banned.collect())
    )
}

pub fn player_changed(response: &Response) -> String {
    let change = match response {
        Response::Unchanged(why) => return why.clone(),
        Response::Online(online) => return online.names.join(", "),
        Response::Changed(change) => change,
    };
    match change {
        Change::Whitelisted(name) => format!("{name} is on the whitelist now."),
        Change::Unwhitelisted(name) => format!("{name} isn't on the whitelist any more."),
        Change::Opped(name) => format!("{name} is an operator now."),
        Change::Deopped(name) => format!("{name} isn't an operator any more."),
        Change::Banned { name, reason } => format!("{name} is banned now: {reason}"),
        Change::Pardoned(name) => format!("{name} isn't banned any more."),
        Change::Kicked(name) => format!("{name} was kicked."),
        Change::OnlyListed(true) => "Only listed players can join now.".to_owned(),
        Change::OnlyListed(false) => "Everybody can join now.".to_owned(),
    }
}

/// After `loaders install`, on two lines.
pub fn loader_installed(
    kind: LoaderKind,
    version: &str,
    game: &str,
    installed: &Installed,
) -> String {
    format!(
        "{} {version} for Minecraft {game} is installed as {}.\nWhat its setup printed: {}\n",
        kind.name(),
        installed.profile_id,
        installed.log.display()
    )
}
