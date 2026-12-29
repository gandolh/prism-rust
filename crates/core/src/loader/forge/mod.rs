//! Forge and NeoForge. Neither has a finished profile: each version is an installer jar, whose lists
//! say which libraries to have and which programs to run. This does that work; the installer itself
//! never runs.

pub(crate) mod installer;
mod legacy;
pub(crate) mod processors;
mod spec0;
mod versions;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use super::{LoaderKind, LoaderVersion, Side, profile_file};
use crate::error::{Error, ErrorKind};
use crate::fs::write_atomic;
use crate::install::{self, InstallOptions, client_jar};
use crate::java;
use crate::meta::cache::blocking;
use crate::meta::rules::{Features, RuleContext};
use crate::meta::version::Version;
use crate::net::client::Client;
use crate::net::download::DownloadOptions;
use crate::paths::DataPaths;
use crate::platform::{Platform, os_version};
use crate::task::{JobContext, Stage};
use installer::Installer;
use processors::Setup;

/// Whose loader it is. NeoForge began as a copy of Forge, and its installers are Forge's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Maker {
    Forge,
    NeoForge,
}

impl Maker {
    fn of(kind: LoaderKind) -> Option<Self> {
        match kind {
            LoaderKind::Forge => Some(Self::Forge),
            LoaderKind::NeoForge => Some(Self::NeoForge),
            LoaderKind::Fabric | LoaderKind::Quilt => None,
        }
    }

    /// What players call it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Forge => LoaderKind::Forge.name(),
            Self::NeoForge => LoaderKind::NeoForge.name(),
        }
    }
}

/// A lock for each version that was installed since the launcher started: one install of it runs at a
/// time, and a second waits and finds everything done.
static INSTALLS: Mutex<BTreeMap<String, Arc<tokio::sync::Mutex<()>>>> = Mutex::new(BTreeMap::new());

/// What [`super::install`] left of a Forge or NeoForge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    /// The name of its folder in `versions/`.
    pub profile_id: String,
    /// What the installer's programs printed, the last time they ran.
    pub log: PathBuf,
}

pub(super) async fn versions(
    maker: Maker,
    game: &str,
    client: &Client,
    paths: &DataPaths,
) -> Result<Vec<LoaderVersion>, Error> {
    versions::versions(maker, game, client, paths).await
}

/// The game first, because the installer's programs read its jar and run on its Java. What is there
/// already is only checked.
pub(super) async fn install(
    maker: Maker,
    version: &str,
    game: &str,
    client: &Client,
    paths: &DataPaths,
    options: &InstallOptions,
    job_ctx: &JobContext,
) -> Result<(), Error> {
    let own = {
        let mut installs = INSTALLS.lock().unwrap_or_else(PoisonError::into_inner);
        let key = format!("{maker:?} {version} {game} {}", paths.root.display());
        Arc::clone(installs.entry(key).or_default())
    };
    let _only = or_cancelled(job_ctx, async { Ok(own.lock().await) }).await?;
    // Java can't read Windows' `\\?\` paths.
    let paths = &DataPaths {
        root: dunce::simplified(&paths.root).to_owned(),
        ..paths.clone()
    };
    let vanilla = Version::load(game, client, paths).await?;
    let java = java::ensure(&vanilla, Platform::current()?, paths, client, job_ctx).await?;
    let rule_ctx = RuleContext {
        platform: java.choice.runtime_platform,
        os_version: os_version(),
        features: Features::default(),
    };
    install::install(&vanilla, &rule_ctx, paths, client, options, job_ctx).await?;
    let (_, minecraft_jar) = client_jar::item(&vanilla, paths)?;

    let mut download_options = DownloadOptions::new(paths, options.concurrency);
    download_options.verify = options.verify;
    download_options.stage = Stage::InstallingLoader(maker.name());
    let artifact = versions::artifact(maker, version, game, client, paths);
    let artifact = or_cancelled(job_ctx, artifact).await?;
    let place = installer::place(maker, &artifact, paths)?;
    let fetched = place.fetch(client, &download_options, job_ctx).await?;
    let Some(installer) = fetched else {
        return Err(versions::no_installer(maker, version, game));
    };
    installer.check_game(game)?;
    let installer = Arc::new(installer);
    let wanted = installer::Libraries {
        side: Side::Client,
        rule_ctx: &rule_ctx,
        folder: &paths.libraries(),
    };
    let libraries = wanted
        .put(&installer, client, &download_options, job_ctx)
        .await?;

    let id = &installer.version.id;
    let profile = profile_file(id, paths)?;
    let setup = Setup {
        side: Side::Client,
        java: with_console(&java.java),
        minecraft_jar,
        root: paths.root.clone(),
        marker: profile.with_file_name("processors-client.toml"),
        log: log_file(id, paths),
        libraries,
        stage: if profile.exists() {
            Stage::PreparingLoader(maker.name())
        } else {
            Stage::InstallingLoader(maker.name())
        },
        installer: Arc::clone(&installer),
    };
    setup.run(options.verify, client, job_ctx).await?;
    store_profile(profile, installer).await
}

/// What there is of an installed version. Asks no server.
pub async fn installed(
    kind: LoaderKind,
    version: &str,
    game: &str,
    paths: &DataPaths,
) -> Result<Installed, Error> {
    let missing = || {
        let what = format!("{} {version} for {game} isn't installed", kind.name());
        Error::new(ErrorKind::Other, what)
    };
    let maker = Maker::of(kind).ok_or_else(missing)?;
    let artifact = versions::known_artifact(maker, version, game, paths).await?;
    let place = installer::place(maker, &artifact.ok_or_else(missing)?, paths)?;
    let installer = place.read_saved().await?.ok_or_else(missing)?;
    Ok(Installed {
        log: log_file(&installer.version.id, paths),
        profile_id: installer.version.id,
    })
}

fn log_file(profile_id: &str, paths: &DataPaths) -> PathBuf {
    paths.logs().join(format!("{profile_id}.log"))
}

/// Last, so that a profile is there only when all of its files are. Forge 47.1.5 and NeoForge 47.1.5
/// for 1.20.1 are different and have the same id, so the text is compared too.
async fn store_profile(file: PathBuf, installer: Arc<Installer>) -> Result<(), Error> {
    blocking(move || {
        let text = &installer.version_text;
        if std::fs::read(&file).is_ok_and(|stored| stored == *text) {
            return Ok(());
        }
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder).map_err(|err| Error::io(folder, err))?;
        }
        write_atomic(&file, text)
    })
    .await
}

/// `javaw.exe`, which starts the game, throws away what a program prints.
fn with_console(java: &Path) -> PathBuf {
    if java.file_name().is_some_and(|name| name == "javaw.exe") {
        java.with_file_name("java.exe")
    } else {
        java.to_owned()
    }
}

/// For work that doesn't look at the job's cancel itself.
async fn or_cancelled<T>(
    job_ctx: &JobContext,
    work: impl Future<Output = Result<T, Error>>,
) -> Result<T, Error> {
    let done = job_ctx.cancel.run_until_cancelled(work).await;
    done.unwrap_or_else(|| Err(cancelled()))
}

fn cancelled() -> Error {
    Error::new(ErrorKind::Cancelled, "setting up a loader")
}
