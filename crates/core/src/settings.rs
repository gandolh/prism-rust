//! `settings.toml`, the launcher's own settings. Every setting is registered here, with its default.

use std::num::NonZeroU32;

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::error::{Error, ErrorKind};
use crate::fs::{self, Stored};
use crate::paths::DataPaths;

const FILE: &str = "settings.toml";
const FORMAT_VERSION: u32 = 1;
const FIRST_NAME: &str = "Player";
pub const MOST_DOWNLOADS: u8 = 16;

/// Why a file of ours can't be read.
pub(crate) type FileProblem = Box<dyn std::error::Error + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Settings {
    pub format_version: u32,
    /// 1 to [`MOST_DOWNLOADS`].
    pub concurrent_downloads: u8,
    /// For installations that don't say. `None` is the version's own default, or a part of this
    /// computer's memory.
    pub default_memory_mb: Option<u32>,
    /// The id of the installation the player picked last. It may be gone.
    pub selected_installation: Option<String>,
    /// The name a development build plays under without an account. In the file only once it was
    /// changed, so that a player's build never writes it.
    #[serde(skip_serializing_if = "is_first_name")]
    pub offline_name: String,
    /// Keys this version doesn't know, written back as they were.
    #[serde(flatten)]
    pub extra: toml::Table,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            format_version: FORMAT_VERSION,
            concurrent_downloads: 6,
            default_memory_mb: None,
            selected_installation: None,
            offline_name: FIRST_NAME.to_owned(),
            extra: toml::Table::new(),
        }
    }
}

#[derive(Debug)]
pub struct LoadedSettings {
    pub settings: Settings,
    pub warning: Option<SettingsWarning>,
}

/// What the player should hear about their settings file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsWarning {
    /// No copy could be read: these are the defaults, and the file is now `settings.toml.broken`.
    BrokenFileKept,
    /// A newer Prism Rust wrote the file, so [`Settings::save`] refuses to replace it.
    NewerVersion,
}

impl Settings {
    /// Writes nothing, except that a file nobody can read is renamed out of the way: hold the
    /// [`DataLock`](crate::lock::DataLock).
    pub fn load(paths: &DataPaths) -> Result<LoadedSettings, Error> {
        let file = paths.settings_file();
        let (settings, warning) = match fs::read_with_backup(&file, parse)? {
            Stored::Missing => (Self::default(), None),
            Stored::Main(settings) | Stored::Backup(settings) => {
                let newer = settings.format_version > FORMAT_VERSION;
                (settings, newer.then_some(SettingsWarning::NewerVersion))
            }
            Stored::Damaged(err) => {
                tracing::warn!(error = &err as &dyn std::error::Error, "using defaults");
                // With only a damaged `.bak` left, an earlier start has moved the file already.
                let found = file.exists();
                if found {
                    fs::rename_retry(&file, &paths.root.join("settings.toml.broken"))?;
                }
                let warning = found.then_some(SettingsWarning::BrokenFileKept);
                (Self::default(), warning)
            }
        };
        Ok(LoadedSettings { settings, warning })
    }

    /// Keeps the keys in `extra`, not the file's comments. A file from a newer version is
    /// `Unsupported` and stays as it is.
    pub fn save(&self, paths: &DataPaths) -> Result<(), Error> {
        if self.format_version > FORMAT_VERSION {
            return Err(Error::new(
                ErrorKind::Unsupported,
                "settings.toml was saved by a newer Prism Rust; changes won't be saved.",
            ));
        }
        let text = toml::to_string_pretty(self).map_err(|err| {
            Error::new(ErrorKind::Other, "settings can't be written as TOML").with_source(err)
        })?;
        fs::write_atomic(&paths.settings_file(), text.as_bytes())
    }
}

fn is_first_name(name: &str) -> bool {
    name == FIRST_NAME
}

/// Each key is read alone, so one that can't be used doesn't reset the others.
fn parse(bytes: &[u8]) -> Result<Settings, FileProblem> {
    let mut table: toml::Table = std::str::from_utf8(bytes)?.parse()?;
    let format_version = take_format_version(&mut table)?;
    let defaults = Settings::default();
    Ok(Settings {
        format_version,
        concurrent_downloads: take(&mut table, "concurrent_downloads", FILE)
            .map_or(defaults.concurrent_downloads, clamped_downloads),
        default_memory_mb: take::<NonZeroU32>(&mut table, "default_memory_mb", FILE).map(u32::from),
        selected_installation: take(&mut table, "selected_installation", FILE),
        offline_name: take(&mut table, "offline_name", FILE).unwrap_or(defaults.offline_name),
        extra: table,
    })
}

/// Takes a known key out of a file's table. A value it can't have counts as none.
pub(crate) fn take<T: DeserializeOwned>(
    table: &mut toml::Table,
    key: &str,
    file: &str,
) -> Option<T> {
    let value = table.remove(key)?.try_into();
    value
        .inspect_err(|err: &toml::de::Error| {
            tracing::warn!(
                "{key} in {file} can't be used, so its default is: {}",
                err.message()
            );
        })
        .ok()
}

/// Without a number that says how to read the rest, the file is damaged. Without the key it is one
/// somebody typed.
pub(crate) fn take_format_version(table: &mut toml::Table) -> Result<u32, FileProblem> {
    let Some(value) = table.remove("format_version") else {
        return Ok(1);
    };
    let version = value.as_integer().ok_or("format_version isn't a number")?;
    Ok(u32::try_from(version.max(1)).unwrap_or(u32::MAX))
}

/// 300 is a request for the most.
fn clamped_downloads(asked: i64) -> u8 {
    let used = asked.clamp(1, MOST_DOWNLOADS.into());
    if used != asked {
        tracing::warn!("concurrent_downloads in {FILE} is {asked}; using {used} (1 to 16)");
    }
    u8::try_from(used).unwrap_or(MOST_DOWNLOADS)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    struct Folder {
        dir: tempfile::TempDir,
        paths: DataPaths,
    }

    impl Folder {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let paths = DataPaths::current(Some(dir.path().to_owned())).unwrap();
            Self { dir, paths }
        }

        fn write(&self, name: &str, text: &str) {
            fs::write(self.dir.path().join(name), text).unwrap();
        }

        fn read(&self, name: &str) -> Option<String> {
            fs::read_to_string(self.dir.path().join(name)).ok()
        }

        fn load(&self) -> LoadedSettings {
            Settings::load(&self.paths).unwrap()
        }
    }

    #[test]
    fn no_file_gives_defaults_and_writes_nothing() {
        let folder = Folder::new();
        let loaded = folder.load();
        assert_eq!(loaded.settings.format_version, 1);
        assert_eq!(loaded.settings.concurrent_downloads, 6);
        assert_eq!(loaded.warning, None);
        assert_eq!(fs::read_dir(folder.dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn what_the_player_chose_is_read_again() {
        let folder = Folder::new();
        let mut settings = folder.load().settings;
        assert_eq!(settings.default_memory_mb, None);
        assert_eq!(settings.selected_installation, None);
        assert_eq!(settings.offline_name, "Player");
        settings.save(&folder.paths).unwrap();
        assert_eq!(folder.load().settings, settings);

        settings.default_memory_mb = Some(3072);
        settings.selected_installation = Some("1a2b3c4d".to_owned());
        settings.offline_name = "Alex_01".to_owned();
        settings.save(&folder.paths).unwrap();
        assert_eq!(folder.load().settings, settings);
        let saved: toml::Table = folder.read("settings.toml").unwrap().parse().unwrap();
        let expected: toml::Table = r#"
            format_version = 1
            concurrent_downloads = 6
            default_memory_mb = 3072
            selected_installation = "1a2b3c4d"
            offline_name = "Alex_01"
        "#
        .parse()
        .unwrap();
        assert_eq!(saved, expected);
    }

    /// What the launcher wrote before it had installations.
    #[test]
    fn a_file_with_the_version_played_last_still_reads_and_keeps_it() {
        let folder = Folder::new();
        let old = "format_version = 1\nconcurrent_downloads = 9\nlast_version = \"26.4.1\"\n\
                   offline_name = \"Alex_01\"\n";
        folder.write("settings.toml", old);
        let loaded = folder.load();
        assert_eq!(loaded.warning, None);
        assert_eq!(loaded.settings.concurrent_downloads, 9);
        assert_eq!(loaded.settings.offline_name, "Alex_01");
        loaded.settings.save(&folder.paths).unwrap();
        let saved: toml::Table = folder.read("settings.toml").unwrap().parse().unwrap();
        assert_eq!(saved, old.parse::<toml::Table>().unwrap());
    }

    #[test]
    fn a_setting_of_another_type_leaves_the_others_alone() {
        let folder = Folder::new();
        folder.write(
            "settings.toml",
            r#"
                concurrent_downloads = "many"
                default_memory_mb = -1
                selected_installation = "1a2b3c4d"
                offline_name = 7
                theme = "dark"
            "#,
        );
        let loaded = folder.load();
        assert_eq!(loaded.warning, None);
        let settings = loaded.settings;
        assert_eq!(settings.concurrent_downloads, 6);
        assert_eq!(settings.default_memory_mb, None);
        assert_eq!(settings.selected_installation.as_deref(), Some("1a2b3c4d"));
        assert_eq!(settings.offline_name, "Player");

        settings.save(&folder.paths).unwrap();
        let saved: toml::Table = folder.read("settings.toml").unwrap().parse().unwrap();
        let expected: toml::Table = r#"
            format_version = 1
            concurrent_downloads = 6
            selected_installation = "1a2b3c4d"
            theme = "dark"
        "#
        .parse()
        .unwrap();
        assert_eq!(saved, expected);
    }

    #[test]
    fn unknown_keys_survive_a_save() {
        let folder = Folder::new();
        folder.write(
            "settings.toml",
            r#"
                theme = "dark"
                since = 2026-12-22
                concurrent_downloads = 3
                [window]
                size = [1280, 720]
                [window.last]
                screen = 2
            "#,
        );
        let mut settings = folder.load().settings;
        assert_eq!(settings.concurrent_downloads, 3);
        settings.concurrent_downloads = 4;
        settings.save(&folder.paths).unwrap();

        let saved: toml::Table = folder.read("settings.toml").unwrap().parse().unwrap();
        let expected: toml::Table = r#"
            format_version = 1
            concurrent_downloads = 4
            theme = "dark"
            since = 2026-12-22
            [window]
            size = [1280, 720]
            [window.last]
            screen = 2
        "#
        .parse()
        .unwrap();
        assert_eq!(saved, expected);
    }

    #[test]
    fn concurrent_downloads_stay_between_1_and_16() {
        let folder = Folder::new();
        for (asked, used) in [
            ("-3", 1),
            ("0", 1),
            ("1", 1),
            ("16", 16),
            ("17", 16),
            ("300", 16),
        ] {
            folder.write("settings.toml", &format!("concurrent_downloads = {asked}"));
            let loaded = folder.load();
            assert_eq!(loaded.settings.concurrent_downloads, used, "{asked}");
            assert_eq!(loaded.warning, None, "{asked} is not a damaged file");
        }
    }

    #[test]
    fn a_damaged_file_falls_back_to_the_backup() {
        let folder = Folder::new();
        folder.write("settings.toml", "concurrent_downl");
        folder.write("settings.toml.bak", "concurrent_downloads = 9");
        let loaded = folder.load();
        assert_eq!(loaded.settings.concurrent_downloads, 9);
        assert_eq!(loaded.warning, None);
        assert_eq!(folder.read("settings.toml.broken"), None);
    }

    #[test]
    fn a_file_no_copy_of_which_parses_is_kept_as_broken() {
        let folder = Folder::new();
        folder.write("settings.toml", "concurrent_downloads");
        folder.write("settings.toml.bak", "format_version = \"one\"");
        let loaded = folder.load();
        assert_eq!(loaded.settings, Settings::default());
        assert_eq!(loaded.warning, Some(SettingsWarning::BrokenFileKept));
        assert_eq!(folder.read("settings.toml"), None);

        // The next start finds the damaged `.bak` alone. It must not replace the file just kept.
        let again = folder.load();
        assert_eq!(again.settings, Settings::default());
        assert_eq!(again.warning, None);
        assert_eq!(
            folder.read("settings.toml.broken").as_deref(),
            Some("concurrent_downloads")
        );
    }

    #[test]
    fn a_newer_file_loads_and_is_left_alone() {
        let folder = Folder::new();
        for (text, downloads) in [
            ("format_version = 2\nconcurrent_downloads = 8", 8),
            // The newer version gave the key another type.
            ("format_version = 3\nconcurrent_downloads = \"auto\"", 6),
        ] {
            folder.write("settings.toml", text);
            let loaded = folder.load();
            assert_eq!(loaded.settings.concurrent_downloads, downloads);
            assert_eq!(loaded.warning, Some(SettingsWarning::NewerVersion));

            let refused = loaded.settings.save(&folder.paths).unwrap_err();
            assert_eq!(refused.kind(), ErrorKind::Unsupported);
            assert_eq!(folder.read("settings.toml").as_deref(), Some(text));
        }
    }
}
