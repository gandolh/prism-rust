//! The dev CLI's own sentences. The words for a failure are core's `Error::sentence()`.

use prism_rust_core::loader::LoaderKind;
use prism_rust_core::loader::forge::Installed;
use prism_rust_core::paths::PathWarning;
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
