//! Where the launcher keeps its files.

use std::env;
use std::path::PathBuf;

use crate::error::{Error, ErrorKind};

/// Leaves room for the game's own files under Windows' limit of 260.
const LONG_PATH_CHARS: usize = 200;

/// Everything the location of the data folder depends on, so that tests on one system cover all
/// three. [`DataPaths::current`] fills it from the real computer.
#[derive(Debug, Clone)]
pub struct PathInputs {
    /// As `std::env::consts::OS` spells it: `windows`, `macos`, `linux`. Any other system gets
    /// Linux's folders.
    pub os: &'static str,
    /// `dirs::data_local_dir()`: on Windows the Local folder, never Roaming.
    pub data_dir: Option<PathBuf>,
    /// `dirs::cache_dir()`; read on Linux only.
    pub cache_dir: Option<PathBuf>,
    pub exe_dir: Option<PathBuf>,
    /// Whether `portable.txt` exists beside the exe.
    pub portable_txt: bool,
    /// The dev CLI's `--data-dir`, absolute.
    pub flag: Option<PathBuf>,
}

/// The data folder and everything in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataPaths {
    pub root: PathBuf,
    /// Safe to delete. Inside `root`, except in Linux's default place.
    pub cache: PathBuf,
    /// `portable.txt` put the data folder beside the exe.
    pub portable: bool,
}

/// Why Java or the game may fail in this data folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathWarning {
    LongPath { chars: usize },
    ExclamationMark,
}

impl DataPaths {
    /// The flag wins over `portable.txt`, which wins over the system's default folder.
    pub fn resolve(inputs: PathInputs) -> Result<Self, Error> {
        if let Some(root) = inputs.flag {
            // The lock covers one data folder, so two of them never share a cache.
            return Ok(Self::with_cache_inside(root, false));
        }
        if inputs.portable_txt
            && let Some(root) = inputs.exe_dir
        {
            return Ok(Self::with_cache_inside(root, true));
        }
        let data_dir = known_folder(inputs.data_dir, "data")?;
        if matches!(inputs.os, "windows" | "macos") {
            return Ok(Self::with_cache_inside(data_dir.join("PrismRust"), false));
        }
        Ok(Self {
            root: data_dir.join("prism-rust"),
            cache: known_folder(inputs.cache_dir, "cache")?.join("prism-rust"),
            portable: false,
        })
    }

    /// [`DataPaths::resolve`] for this computer. `flag` is the dev CLI's `--data-dir`; a relative one
    /// is taken from the current folder.
    pub fn current(flag: Option<PathBuf>) -> Result<Self, Error> {
        let flag = flag
            .map(|path| std::path::absolute(&path).map_err(|err| Error::io(path, err)))
            .transpose()?;
        let exe_dir = env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(PathBuf::from));
        let portable_txt = exe_dir
            .as_ref()
            .is_some_and(|dir| dir.join("portable.txt").exists());
        Self::resolve(PathInputs {
            os: env::consts::OS,
            data_dir: dirs::data_local_dir(),
            cache_dir: dirs::cache_dir(),
            exe_dir,
            portable_txt,
            flag,
        })
    }

    fn with_cache_inside(root: PathBuf, portable: bool) -> Self {
        Self {
            cache: root.join("cache"),
            root,
            portable,
        }
    }

    /// Creates the data, cache and logs folders. The others are made by whoever fills them.
    pub fn ensure(&self) -> Result<(), Error> {
        for folder in [&self.root, &self.cache, &self.logs()] {
            std::fs::create_dir_all(folder).map_err(|err| Error::io(folder, err))?;
        }
        Ok(())
    }

    pub fn warnings(&self) -> Vec<PathWarning> {
        let path = self.root.to_string_lossy();
        let chars = path.chars().count();
        let mut warnings = Vec::new();
        if chars > LONG_PATH_CHARS {
            warnings.push(PathWarning::LongPath { chars });
        }
        if path.contains('!') {
            warnings.push(PathWarning::ExclamationMark);
        }
        warnings
    }

    pub fn settings_file(&self) -> PathBuf {
        self.root.join("settings.toml")
    }

    pub fn installations(&self) -> PathBuf {
        self.root.join("installations")
    }

    pub fn libraries(&self) -> PathBuf {
        self.root.join("libraries")
    }

    pub fn assets(&self) -> PathBuf {
        self.root.join("assets")
    }

    pub fn versions(&self) -> PathBuf {
        self.root.join("versions")
    }

    pub fn runtimes(&self) -> PathBuf {
        self.root.join("runtimes")
    }

    pub fn servers(&self) -> PathBuf {
        self.root.join("servers")
    }

    pub fn meta(&self) -> PathBuf {
        self.root.join("meta")
    }

    pub fn cache_files(&self) -> PathBuf {
        self.cache.join("files")
    }

    pub fn cache_partial(&self) -> PathBuf {
        self.cache.join("partial")
    }

    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }

    pub fn lock_file(&self) -> PathBuf {
        self.root.join("prism-rust.lock")
    }
}

fn known_folder(folder: Option<PathBuf>, name: &str) -> Result<PathBuf, Error> {
    folder.ok_or_else(|| {
        Error::new(
            ErrorKind::Other,
            format!("this user has no {name} folder: no home folder is set"),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linux() -> PathInputs {
        PathInputs {
            os: "linux",
            data_dir: Some("/home/ana/.local/share".into()),
            cache_dir: Some("/home/ana/.cache".into()),
            exe_dir: Some("/opt/prism".into()),
            portable_txt: false,
            flag: None,
        }
    }

    fn paths(root: &str, cache: &str, portable: bool) -> DataPaths {
        DataPaths {
            root: root.into(),
            cache: cache.into(),
            portable,
        }
    }

    #[test]
    fn linux_keeps_its_cache_apart() {
        assert_eq!(
            DataPaths::resolve(linux()).unwrap(),
            paths(
                "/home/ana/.local/share/prism-rust",
                "/home/ana/.cache/prism-rust",
                false
            )
        );
    }

    #[test]
    fn windows_and_macos_keep_the_cache_inside() {
        let windows = PathInputs {
            os: "windows",
            data_dir: Some("/Users/ana/AppData/Local".into()),
            cache_dir: Some("/Users/ana/AppData/Local".into()),
            ..linux()
        };
        assert_eq!(
            DataPaths::resolve(windows).unwrap(),
            paths(
                "/Users/ana/AppData/Local/PrismRust",
                "/Users/ana/AppData/Local/PrismRust/cache",
                false
            )
        );
        let macos = PathInputs {
            os: "macos",
            data_dir: Some("/Users/ana/Library/Application Support".into()),
            cache_dir: Some("/Users/ana/Library/Caches".into()),
            ..linux()
        };
        assert_eq!(
            DataPaths::resolve(macos).unwrap(),
            paths(
                "/Users/ana/Library/Application Support/PrismRust",
                "/Users/ana/Library/Application Support/PrismRust/cache",
                false
            )
        );
    }

    #[test]
    fn the_flag_beats_portable_txt_which_beats_the_default() {
        for os in ["linux", "windows", "macos"] {
            let portable = PathInputs {
                os,
                portable_txt: true,
                ..linux()
            };
            assert_eq!(
                DataPaths::resolve(portable.clone()).unwrap(),
                paths("/opt/prism", "/opt/prism/cache", true),
                "{os}"
            );
            let flagged = PathInputs {
                flag: Some("/tmp/scratch".into()),
                ..portable
            };
            assert_eq!(
                DataPaths::resolve(flagged).unwrap(),
                paths("/tmp/scratch", "/tmp/scratch/cache", false),
                "{os}"
            );
        }
    }

    #[test]
    fn a_user_without_a_home_folder_needs_the_flag() {
        let homeless = PathInputs {
            data_dir: None,
            cache_dir: None,
            ..linux()
        };
        assert_eq!(
            DataPaths::resolve(homeless).unwrap_err().kind(),
            ErrorKind::Other
        );
    }

    #[test]
    fn long_paths_and_exclamation_marks_warn() {
        let warnings = |root: String| paths(&root, "/cache", false).warnings();
        assert_eq!(warnings("/".to_owned() + &"a".repeat(199)), []);
        assert_eq!(
            warnings("/".to_owned() + &"a".repeat(200)),
            [PathWarning::LongPath { chars: 201 }]
        );
        // Characters, not bytes: this path is 101 characters and 201 bytes long.
        assert_eq!(warnings("/".to_owned() + &"ă".repeat(100)), []);
        assert_eq!(
            warnings("/games!/prism".to_owned()),
            [PathWarning::ExclamationMark]
        );
        assert_eq!(
            warnings("/!".to_owned() + &"a".repeat(200)),
            [
                PathWarning::LongPath { chars: 202 },
                PathWarning::ExclamationMark
            ]
        );
    }

    #[test]
    fn ensure_makes_the_folders_every_start_needs() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("new").join("data");
        let paths = DataPaths::current(Some(root.clone())).unwrap();
        paths.ensure().unwrap();
        paths.ensure().unwrap();
        assert!(root.join("cache").is_dir());
        assert!(root.join("logs").is_dir());
    }
}
