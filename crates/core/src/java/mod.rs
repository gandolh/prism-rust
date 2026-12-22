//! Mojang's Java runtimes, the only Java the game runs on: `runtimes/<component>/<platform key>/`,
//! with `<platform key>.toml` beside it saying which one is there.
//!
//! A newer runtime is installed into `<platform key>.new/` and takes the old one's place only when
//! it is whole, which `<platform key>.new.toml` says.

pub mod index;
mod install;
pub mod manifest;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::runtime::Handle;

use crate::error::{Error, ErrorKind};
use crate::fs::{Stored, read_with_backup, remove_retry, rename_retry, write_atomic};
use crate::meta::version::Version;
use crate::net::client::Client;
use crate::net::download::{DownloadItem, DownloadOptions, Verify, download};
use crate::paths::DataPaths;
use crate::platform::{Arch, Os, Platform};
use crate::settings::Settings;
use crate::task::{JobContext, Stage};
use index::{RuntimeChoice, choose};
use install::{Filling, prune};

/// Versions from before Mojang named a runtime in their files run on Java 8.
const UNNAMED_COMPONENT: &str = "jre-legacy";
const HELD_WARNING: &str = "A newer Java was downloaded. It replaces the current one next time, \
                            once no game or server is using it.";

/// An installed runtime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JavaRuntime {
    pub dir: PathBuf,
    /// What to start.
    pub java: PathBuf,
    /// `version_name` is that of the runtime in `dir`. When a newer one couldn't replace it,
    /// `manifest` is the newer one's.
    pub choice: RuntimeChoice,
}

/// What a marker file holds.
#[derive(Debug, Serialize, Deserialize)]
struct Marker {
    format_version: u32,
    manifest_sha1: String,
    version_name: String,
}

/// The program that starts the game. On Windows it is the one that opens no console window.
pub fn java_executable(runtime_dir: &Path, os: Os) -> PathBuf {
    let inside: &[&str] = match os {
        Os::Windows => &["bin", "javaw.exe"],
        Os::Linux => &["bin", "java"],
        Os::MacOs => &["jre.bundle", "Contents", "Home", "bin", "java"],
    };
    inside
        .iter()
        .fold(runtime_dir.to_owned(), |path, part| path.join(part))
}

/// The runtime `version` needs on `host`, installed or updated when Mojang lists another one. With
/// no network the installed one does.
pub async fn ensure(
    version: &Version,
    host: Platform,
    paths: &DataPaths,
    client: &Client,
    job_ctx: &JobContext,
) -> Result<JavaRuntime, Error> {
    let runtime = Runtime::find(version, host, paths, client, job_ctx).await?;
    runtime.ensure(rename_retry).await
}

/// Like [`ensure`], but every file of an installed runtime is hashed again, the damaged and missing
/// ones are downloaded, and the links and modes are made again.
pub async fn repair(
    version: &Version,
    host: Platform,
    paths: &DataPaths,
    client: &Client,
    job_ctx: &JobContext,
) -> Result<JavaRuntime, Error> {
    let runtime = Runtime::find(version, host, paths, client, job_ctx).await?;
    runtime.repair().await
}

type Rename = fn(&Path, &Path) -> Result<(), Error>;

/// One component's folders for one platform, and what is needed to fill them.
#[derive(Clone)]
struct Runtime {
    choice: RuntimeChoice,
    os: Os,
    filling: Filling,
    dir: PathBuf,
    marker: PathBuf,
    new: PathBuf,
    new_marker: PathBuf,
    old: PathBuf,
}

impl Runtime {
    async fn find(
        version: &Version,
        host: Platform,
        paths: &DataPaths,
        client: &Client,
        job_ctx: &JobContext,
    ) -> Result<Self, Error> {
        let component = version
            .java_version
            .as_ref()
            .map_or(UNNAMED_COMPONENT, |java| java.component.as_str());
        if !manifest::is_name(component) {
            return Err(Error::new(
                ErrorKind::Corrupted,
                format!("{component:?} isn't the name of a Java runtime"),
            ));
        }
        // On its own thread: the client's retry holds a `&dyn Error` across its wait, so this
        // future can't move between threads, and a job's future has to.
        let (to_ask, at) = (client.clone(), paths.clone());
        let handle = Handle::current();
        let index = blocking(move || handle.block_on(index::load(&to_ask, &at))).await?;
        let Some(choice) = choose(&index, component, host)? else {
            return Err(unsupported(&version.id, host));
        };
        let settings_paths = paths.clone();
        let loaded = blocking(move || Settings::load(&settings_paths)).await?;
        let base = paths.runtimes().join(component);
        let beside = |suffix: &str| base.join(format!("{}{suffix}", choice.platform_key));
        Ok(Self {
            os: host.os,
            filling: Filling {
                client: client.clone(),
                paths: paths.clone(),
                job: job_ctx.clone(),
                concurrency: loaded.settings.concurrent_downloads,
                verify: Verify::Quick,
            },
            dir: beside(""),
            marker: beside(".toml"),
            new: beside(".new"),
            new_marker: beside(".new.toml"),
            old: beside(".old"),
            choice,
        })
    }

    async fn ensure(self, rename: Rename) -> Result<JavaRuntime, Error> {
        let this = self.clone();
        let (ready, staged) = blocking(move || {
            let ready = this.holds(&this.marker, &this.dir)?;
            Ok((ready, !ready && this.holds(&this.new_marker, &this.new)?))
        })
        .await?;
        if ready {
            return Ok(self.installed(None));
        }
        if !staged && let Err(err) = self.stage().await {
            if err.kind() != ErrorKind::Offline {
                return Err(err);
            }
            let this = self.clone();
            return match blocking(move || this.current()).await? {
                Some(current) => Ok(current),
                None => Err(err),
            };
        }
        let this = self.clone();
        blocking(move || this.swap(rename)).await
    }

    async fn repair(mut self) -> Result<JavaRuntime, Error> {
        let this = self.clone();
        let in_place = blocking(move || {
            let marker = read_marker(&this.marker)?;
            let listed = this.choice.manifest.sha1.to_string();
            Ok(this.dir.is_dir() && marker.is_some_and(|marker| marker.manifest_sha1 == listed))
        })
        .await?;
        if !in_place {
            return self.ensure(rename_retry).await;
        }
        self.filling.verify = Verify::Full;
        let manifest = self.manifest().await?;
        self.filling.fill(&self.dir, &manifest).await?;
        let this = self.clone();
        blocking(move || {
            this.check_binary(&this.dir)?;
            this.write_marker(&this.marker)?;
            Ok(this.installed(None))
        })
        .await
    }

    /// Fills `.new/`, resuming what an earlier try left there.
    async fn stage(&self) -> Result<(), Error> {
        let manifest = self.manifest().await?;
        let (this, listed) = (self.clone(), Arc::clone(&manifest));
        blocking(move || {
            // It stops being true as soon as the folder changes.
            delete_marker(&this.new_marker)?;
            prune(&this.new, &listed)
        })
        .await?;
        self.filling.fill(&self.new, &manifest).await?;
        let this = self.clone();
        blocking(move || {
            this.check_binary(&this.new)?;
            this.write_marker(&this.new_marker)
        })
        .await
    }

    /// The runtime's file list, checked against the index and kept beside it.
    async fn manifest(&self) -> Result<Arc<manifest::Manifest>, Error> {
        let listed = &self.choice.manifest;
        let file = self.filling.paths.meta().join("java-runtime").join(format!(
            "{}-{}.json",
            self.choice.component, self.choice.platform_key
        ));
        let item = DownloadItem::new(vec![listed.url.clone()], &file)
            .size(listed.size)
            .hash(listed.sha1);
        let mut options = DownloadOptions::new(&self.filling.paths, 1);
        options.stage = Stage::Preparing;
        download(
            &self.filling.client,
            vec![item],
            &options,
            &self.filling.job,
        )
        .await?;
        blocking(move || {
            let bytes = std::fs::read(&file).map_err(|err| Error::io(&file, err))?;
            manifest::parse(&bytes).map(Arc::new)
        })
        .await
    }

    /// Puts the whole runtime in `.new/` where the current one is. While something uses that one,
    /// Windows refuses, and it stays.
    fn swap(&self, rename: Rename) -> Result<JavaRuntime, Error> {
        discard(&self.old);
        let replacing = self.dir.exists();
        let moved = if replacing {
            rename(&self.dir, &self.old)
        } else {
            Ok(())
        };
        let swapped = moved.and_then(|()| {
            rename(&self.new, &self.dir).inspect_err(|_| {
                if replacing && let Err(err) = rename(&self.old, &self.dir) {
                    tracing::warn!("the old Java runtime couldn't be put back: {err}");
                }
            })
        });
        if let Err(err) = swapped {
            let held = matches!(err.kind(), ErrorKind::FileInUse | ErrorKind::NoPermission);
            return match self.current()? {
                Some(current) if held => {
                    let error = &err as &dyn std::error::Error;
                    tracing::info!(error, "the newer Java runtime waits for the next start");
                    self.filling.job.warn(HELD_WARNING);
                    Ok(current)
                }
                _ => Err(err),
            };
        }
        self.write_marker(&self.marker)?;
        if let Err(err) = delete_marker(&self.new_marker) {
            tracing::info!("a Java marker stays: {err}");
        }
        discard(&self.old);
        Ok(self.installed(None))
    }

    /// The installed runtime, whatever its age.
    fn current(&self) -> Result<Option<JavaRuntime>, Error> {
        let marker = read_marker(&self.marker)?;
        let usable = java_executable(&self.dir, self.os).is_file();
        Ok(marker
            .filter(|_| usable)
            .map(|marker| self.installed(Some(marker.version_name))))
    }

    fn installed(&self, version_name: Option<String>) -> JavaRuntime {
        let mut choice = self.choice.clone();
        if let Some(name) = version_name {
            choice.version_name = name;
        }
        JavaRuntime {
            java: java_executable(&self.dir, self.os),
            dir: self.dir.clone(),
            choice,
        }
    }

    /// Whether `folder` has a java and `marker` says it is the listed runtime. Files are never
    /// hashed again here.
    fn holds(&self, marker: &Path, folder: &Path) -> Result<bool, Error> {
        let listed = self.choice.manifest.sha1.to_string();
        Ok(
            read_marker(marker)?.is_some_and(|marker| marker.manifest_sha1 == listed)
                && java_executable(folder, self.os).is_file(),
        )
    }

    fn check_binary(&self, folder: &Path) -> Result<(), Error> {
        let java = java_executable(folder, self.os);
        if java.is_file() {
            Ok(())
        } else {
            let what = format!("the Java runtime has no {}", java.display());
            Err(Error::new(ErrorKind::Corrupted, what))
        }
    }

    fn write_marker(&self, file: &Path) -> Result<(), Error> {
        let marker = Marker {
            format_version: 1,
            manifest_sha1: self.choice.manifest.sha1.to_string(),
            version_name: self.choice.version_name.clone(),
        };
        let text = toml::to_string(&marker).map_err(|err| {
            Error::new(ErrorKind::Other, file.display().to_string()).with_source(err)
        })?;
        write_atomic(file, text.as_bytes())
    }
}

/// `None` also for one that can't be parsed: the runtime is then installed again.
fn read_marker(file: &Path) -> Result<Option<Marker>, Error> {
    let parse = |bytes: &[u8]| -> Result<Marker, Box<dyn std::error::Error + Send + Sync>> {
        Ok(toml::from_str(std::str::from_utf8(bytes)?)?)
    };
    Ok(match read_with_backup(file, parse)? {
        Stored::Main(marker) | Stored::Backup(marker) => Some(marker),
        Stored::Missing | Stored::Damaged(_) => None,
    })
}

/// Runs file work where it doesn't hold up downloads.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    let done = tokio::task::spawn_blocking(work).await;
    done.unwrap_or_else(|err| {
        Err(Error::new(
            ErrorKind::Other,
            "the work on Java's files stopped unexpectedly",
        )
        .with_source(err))
    })
}

/// With its `.bak`, which would otherwise be read in its place.
fn delete_marker(file: &Path) -> Result<(), Error> {
    let mut backup = file.as_os_str().to_owned();
    backup.push(".bak");
    for file in [PathBuf::from(backup), file.to_owned()] {
        if file.exists() {
            remove_retry(&file)?;
        }
    }
    Ok(())
}

/// What is in the way of the next swap. A delete that fails is tried again by the next install.
fn discard(folder: &Path) {
    if folder.exists()
        && let Err(err) = remove_retry(folder)
    {
        tracing::info!("an old Java runtime stays: {err}");
    }
}

fn unsupported(id: &str, host: Platform) -> Error {
    let system = match (host.os, host.arch) {
        (Os::Linux, Arch::Aarch64) => "Linux on ARM",
        (Os::Linux, Arch::X86) => "32-bit Linux",
        (Os::Linux, Arch::X86_64) => "Linux",
        (Os::Windows, Arch::X86) => "32-bit Windows",
        (Os::Windows, Arch::Aarch64) => "Windows on ARM",
        (Os::Windows, Arch::X86_64) => "Windows",
        (Os::MacOs, _) => "macOS",
    };
    Error::new(
        ErrorKind::Unsupported,
        format!(
            "Minecraft {id} can't run on this computer: Mojang doesn't publish the Java it needs \
             for {system}."
        ),
    )
}
