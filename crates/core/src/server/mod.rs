//! Local servers: made, set up, started and stopped, each in a folder of its own.

pub mod console;
mod crash;
mod eula;
mod forge;
mod forge_legacy;
pub mod lan;
mod loaders;
mod model;
pub mod mods;
pub mod players;
mod process;
pub mod profiles;
pub mod properties;
mod store;

use std::path::{Path, PathBuf};

use tokio::runtime::Handle;

use crate::error::{Error, ErrorKind};
use crate::install::check_supported;
use crate::java;
use crate::loader::LoaderKind;
use crate::meta::manifest::VersionType;
use crate::meta::version::{RemoteFile, Version};
use crate::net::Url;
use crate::net::client::Client;
use crate::net::download::{DownloadItem, DownloadOptions, Hash, download};
use crate::paths::DataPaths;
use crate::platform::Platform;
use crate::settings::Settings;
use crate::task::{JobContext, JobHandle, Stage, spawn_job};

use mods::{Notes, Source};

pub use crash::{CrashCause, LoadCrash, Pattern, explain_crash};
pub use eula::{EULA_LINK, EULA_NEEDED, accept_eula, is_eula_accepted};
pub use loaders::{check_loader, not_yet};
pub use model::{
    DEFAULT_MEMORY_MB, DEFAULT_PORT, LOADER_MEMORY_MB, NewServer, Server, check_player_name,
};
pub use process::{
    EndReason, Ended, Log4jFix, RunningServer, ServerCommand, State, is_port_free, is_running,
    log4j_args, next_free_port, running, spawn, stop_all,
};
pub use store::{Entry, ServerStore, Unusable};

/// 25w35a, from which on PvP is a game rule and `server.properties` has no `pvp`.
const PVP_IS_A_RULE: &str = "2025-08-26T11:51:22+00:00";

/// How far a start goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartMode {
    /// For a server whose EULA the player has accepted.
    Play,
    /// For one whose EULA nobody has accepted: it ends by saying so, which proves its files.
    UntilEula,
}

/// Downloads a server and what it runs on, and lets it write its settings, which it does without
/// starting. `with_snapshots` lets a snapshot be one. The caller holds the
/// [`DataLock`](crate::lock::DataLock).
pub fn create(
    new: NewServer,
    with_snapshots: bool,
    store: &ServerStore,
    paths: &DataPaths,
    client: &Client,
    handle: &Handle,
) -> JobHandle<Server> {
    let (store, paths, client) = (store.clone(), paths.clone(), client.clone());
    spawn_job(handle, move |ctx| async move {
        let made = make(
            new,
            &Source::Nothing,
            with_snapshots,
            &store,
            &paths,
            &client,
            &ctx,
        );
        Ok(made.await?.server)
    })
}

/// A new server, and what became of the files it was to have.
#[derive(Debug, Clone, PartialEq)]
pub struct Made {
    pub server: Server,
    pub notes: Notes,
}

/// The same with the mods of an installation, or with a modpack's files. A modpack says itself which
/// version of the game and which loader it is for. A snapshot is no question here: somebody picked it
/// for the installation, or for the modpack.
pub fn create_from(
    mut new: NewServer,
    source: Source,
    store: &ServerStore,
    paths: &DataPaths,
    client: &Client,
    handle: &Handle,
) -> JobHandle<Made> {
    if let Source::Pack(pack, _) = &source {
        new.minecraft.clone_from(&pack.plan.minecraft);
        new.loader.clone_from(&pack.plan.loader);
    }
    let (store, paths, client) = (store.clone(), paths.clone(), client.clone());
    spawn_job(handle, move |ctx| async move {
        make(new, &source, true, &store, &paths, &client, &ctx).await
    })
}

async fn make(
    new: NewServer,
    source: &Source,
    with_snapshots: bool,
    store: &ServerStore,
    paths: &DataPaths,
    client: &Client,
    ctx: &JobContext,
) -> Result<Made, Error> {
    let minecraft = new.minecraft.clone();
    let server = Server::new(new)?;
    let version = Version::load(&minecraft, client, paths).await?;
    check_supported(&version)?;
    if version.kind == Some(VersionType::Snapshot) && !with_snapshots {
        let words = format!("Minecraft {minecraft} is a snapshot. Allow snapshots to use it.");
        return Err(Error::new(ErrorKind::Invalid, words));
    }
    loaders::check(&server, client, paths).await?;
    let own_paths = paths.clone();
    let settings = store::blocking(move || Settings::load(&own_paths)).await?;
    let options = DownloadOptions::new(paths, settings.settings.concurrent_downloads);
    let mut notes = Notes::default();
    let filled = &mut notes;
    let fill = |server: Server, folder: PathBuf| async move {
        *filled = mods::fill(source, &server, &folder, client, options, ctx).await?;
        let runs = prepare(&version, &server, &folder, paths, client, ctx).await?;
        ctx.start_stage(Stage::Preparing, 0, 0);
        write_settings(&runs, &server, &folder, store, ctx).await
    };
    let server = store.create(server, fill).await?;
    Ok(Made { server, notes })
}

/// Starts a server. The job ends when its process runs; [`RunningServer::state`] says when players
/// can join. The caller holds the [`DataLock`](crate::lock::DataLock) until the server has ended.
pub fn start(
    id: &str,
    mode: StartMode,
    store: &ServerStore,
    paths: &DataPaths,
    client: &Client,
    handle: &Handle,
) -> JobHandle<RunningServer> {
    let (id, store) = (id.to_owned(), store.clone());
    let (paths, client) = (paths.clone(), client.clone());
    spawn_job(handle, move |ctx| async move {
        start_now(&id, mode, &store, &paths, &client, &ctx).await
    })
}

async fn start_now(
    id: &str,
    mode: StartMode,
    store: &ServerStore,
    paths: &DataPaths,
    client: &Client,
    ctx: &JobContext,
) -> Result<RunningServer, Error> {
    let mut server = store.get(id).await?;
    let refused = |words: &str| Err(Error::new(ErrorKind::Invalid, words));
    if is_running(id) {
        // Its own port would look taken.
        return refused(process::ALREADY_RUNNING);
    }
    match (mode, is_eula_accepted(store, id).await?) {
        (StartMode::Play, false) => return refused(EULA_NEEDED),
        (StartMode::UntilEula, true) => {
            return refused("This server's EULA is accepted, so it wouldn't stop there.");
        }
        _ => {}
    }
    let version = Version::load(server.minecraft(), client, paths).await?;
    let folder = store.folder(id);
    let runs = prepare(&version, &server, &folder, paths, client, ctx).await?;
    ctx.start_stage(Stage::Starting, 0, 0);
    // The player may have written another one into the file.
    let port = store.properties(id).await?.port();
    if let Some(port) = port.filter(|port| *port != server.port) {
        server = store.update(id, move |server| server.port = port).await?;
    }
    if mode == StartMode::Play {
        let port = server.port;
        store::blocking(move || process::check_port(port)).await?;
    }
    if ctx.cancel.is_cancelled() {
        return Err(Error::new(ErrorKind::Cancelled, "starting the server"));
    }
    let (own, own_paths) = (server.clone(), paths.clone());
    let memory = store::blocking(move || loaders::memory_for(&own, &own_paths)).await?;
    let memory = [format!("-Xms{memory}M"), format!("-Xmx{memory}M")];
    let command = store::blocking(move || runs.start(&memory, &folder)).await?;
    tracing::info!("starting the server {id}: {command:?}");
    let started = spawn(&command, &server, store)?;
    tracing::info!("the server {id} runs as process {}", started.pid());
    Ok(started)
}

/// Lets players hurt each other, or not. Up to 1.21.8 it is a setting of a stopped server, and since
/// then a rule of a running one.
pub async fn set_pvp(
    id: &str,
    is_on: bool,
    store: &ServerStore,
    paths: &DataPaths,
    client: &Client,
) -> Result<(), Error> {
    let server = store.get(id).await?;
    let version = Version::load(server.minecraft(), client, paths).await?;
    if version
        .release_time
        .as_deref()
        .is_some_and(|time| time >= PVP_IS_A_RULE)
    {
        let Some(running) = running(id) else {
            let words = "From Minecraft 1.21.9 on, PvP is changed while the server runs.";
            return Err(Error::new(ErrorKind::Invalid, words));
        };
        return running.send(&format!("gamerule pvp {is_on}"));
    }
    let edit = move |properties: &mut properties::Properties| {
        properties.set(properties::PVP, if is_on { "true" } else { "false" });
        Ok(())
    };
    store.edit_properties(id, edit).await
}

/// What a server runs on: its Java, and what that is told on every start.
struct Runs {
    java: PathBuf,
    log4j: Option<String>,
    start: Start,
    /// The game's own.
    game_jar: String,
}

/// What a start gives to Java.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Start {
    /// The loader's jar where there is one, or the game's own.
    Jar(String),
    /// Java's arguments, for a server that starts from files with more of them. The memory and the
    /// log4j fix go in [`forge::write_user_args`]'s, which is the first.
    ArgumentFiles(Vec<String>),
}

impl Runs {
    /// The command that opens the server. Blocks.
    fn start(&self, memory: &[String], folder: &Path) -> Result<ServerCommand, Error> {
        match &self.start {
            Start::Jar(jar) => Ok(self.command(memory, jar, &["nogui"], folder)),
            Start::ArgumentFiles(args) => {
                let mut own = memory.to_vec();
                own.extend(self.log4j.clone());
                forge::write_user_args(folder, &own)?;
                Ok(ServerCommand {
                    program: self.java.clone(),
                    args: args.clone(),
                    cwd: folder.to_owned(),
                })
            }
        }
    }

    fn command(
        &self,
        java_args: &[String],
        jar: &str,
        args: &[&str],
        folder: &Path,
    ) -> ServerCommand {
        let mut all = java_args.to_vec();
        all.extend(self.log4j.clone());
        all.extend(
            ["-jar", jar]
                .iter()
                .chain(args)
                .map(|arg| (*arg).to_owned()),
        );
        ServerCommand {
            program: self.java.clone(),
            args: all,
            cwd: folder.to_owned(),
        }
    }
}

/// Makes the server's files and its Java be there and right.
async fn prepare(
    version: &Version,
    server: &Server,
    folder: &Path,
    paths: &DataPaths,
    client: &Client,
    ctx: &JobContext,
) -> Result<Runs, Error> {
    if let Some(loader @ (LoaderKind::Forge | LoaderKind::NeoForge, _)) = server.loader() {
        return forge::prepare_forge_server(loader, version, folder, paths, client, ctx).await;
    }
    let game_jar = loaders::game_jar(server);
    let (items, fix) = files(version, &game_jar, folder)?;
    let options = DownloadOptions::new(paths, 2);
    download(client, items, &options, ctx).await?;
    loaders::prepare(server, folder, paths, client, ctx).await?;
    let java = java::ensure(version, Platform::current()?, paths, client, ctx).await?;
    Ok(Runs {
        java: console_java(&java.java),
        log4j: fix.argument(),
        start: Start::Jar(loaders::start_jar(server).to_owned()),
        game_jar,
    })
}

/// What of Mojang's has to be downloaded into the server's folder, with the game's own jar there.
fn files(
    version: &Version,
    game_jar: &str,
    folder: &Path,
) -> Result<(Vec<DownloadItem>, Log4jFix), Error> {
    let mut items = vec![server_jar(version, &folder.join(game_jar))?];
    let released = version.release_time.as_deref().unwrap_or_default();
    let fix = log4j_args(&version.id, released);
    if let Log4jFix::ConfigFile { name, url, sha1 } = fix {
        let url =
            Url::parse(url).map_err(|err| Error::new(ErrorKind::Other, url).with_source(err))?;
        items.push(DownloadItem::new(vec![url], folder.join(name)).hash(Hash::from_hex(sha1)));
    }
    Ok((items, fix))
}

fn server_jar(version: &Version, place: &Path) -> Result<DownloadItem, Error> {
    let Some(RemoteFile {
        url: Some(url),
        sha1: Some(sha1),
        size,
        ..
    }) = &version.downloads.server
    else {
        let words = format!("Minecraft {} has no server download.", version.id);
        return Err(Error::new(ErrorKind::Unsupported, words));
    };
    let item = DownloadItem::new(vec![url.clone()], place);
    Ok(item.size(*size).hash(*sha1))
}

/// The game's Java on Windows is the one without a console, which a server needs to be typed to.
fn console_java(java: &Path) -> PathBuf {
    // Java can't read Windows' `\\?\` paths.
    let java = dunce::simplified(java);
    if java.file_name().is_some_and(|name| name == "javaw.exe") {
        java.with_file_name("java.exe")
    } else {
        java.to_owned()
    }
}

/// Lets the server write `server.properties` and `eula.txt`, then puts ours into the first. The
/// second stays as it is: `eula=false`. The game's own jar does it, so no mod is loaded for this.
async fn write_settings(
    runs: &Runs,
    server: &Server,
    folder: &Path,
    store: &ServerStore,
    ctx: &JobContext,
) -> Result<(), Error> {
    // A version that doesn't know the first writes them on any start, and stops for the EULA.
    for args in [&["--initSettings", "nogui"][..], &["nogui"]] {
        let run = spawn(
            &runs.command(&[], &runs.game_jar, args, folder),
            server,
            store,
        )?;
        let mut state = run.state();
        tokio::select! {
            _ = state.wait_for(|state| matches!(state, State::Running | State::Stopped(_))) => {}
            () = ctx.cancel.cancelled() => {}
        }
        run.stop();
        let ended = run.wait().await;
        if ctx.cancel.is_cancelled() {
            return Err(Error::new(ErrorKind::Cancelled, "making the server"));
        }
        let written = folder.join(properties::FILE).exists();
        tracing::info!("the server's run with {args:?}: {ended:?}, settings written: {written}");
        if written {
            let (folder, port) = (folder.to_owned(), server.port.to_string());
            return store::blocking(move || {
                let mut properties = store::read_properties(&folder)?;
                properties.set(properties::WHITELIST, "true");
                properties.set(properties::PORT, &port);
                store::write_properties(&folder, &properties)
            })
            .await;
        }
    }
    Err(Error::new(
        ErrorKind::Other,
        "the server wrote no server.properties; the log has its last lines",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_runs_on_the_java_that_has_a_console() {
        let java = |path: &str| console_java(Path::new(path));
        assert_eq!(java("r/bin/javaw.exe"), Path::new("r/bin/java.exe"));
        assert_eq!(java("r/bin/java"), Path::new("r/bin/java"));
    }

    #[test]
    fn a_servers_files_are_mojangs_with_their_sums() {
        let listed = |json: &str| {
            let version: Version = serde_json::from_str(json).unwrap();
            let (items, _) = files(&version, "server.jar", Path::new("s")).unwrap();
            let words = items.iter().map(|item| {
                let place = item.dest.strip_prefix("s").unwrap().display();
                format!("{place} {} {:?} {:?}", item.urls[0], item.hash, item.size)
            });
            words.collect::<Vec<_>>()
        };
        let new = include_str!("../../tests/fixtures/versions/1.21.1.json");
        let sum = "59353fb40c36d304f2035d51e7d6e6baa98dc05c";
        let jar = format!(
            "server.jar https://piston-data.mojang.com/v1/objects/{sum}/server.jar Some({sum}) \
             Some(51627615)"
        );
        assert_eq!(listed(new), [jar]);

        let old = include_str!("../../tests/fixtures/versions/1.7.10.json");
        let jar_sum = "952438ac4e01b4d115c5fc38f891710c4941df29";
        let sum = "4bb89a97a66f350bc9f73b3ca8509632682aea2e";
        let host = "https://launcher.mojang.com/v1/objects";
        let jar = format!("server.jar {host}/{jar_sum}/server.jar Some({jar_sum}) Some(9605030)");
        let config = format!("log4j2_17-111.xml {host}/{sum}/log4j2_17-111.xml Some({sum}) None");
        assert_eq!(listed(old), [jar, config]);

        // Of 1.21.1 without its server, as 1.0 and 1.1 are.
        let mut without: serde_json::Value = serde_json::from_str(new).unwrap();
        without["downloads"]
            .as_object_mut()
            .unwrap()
            .remove("server");
        let version = serde_json::from_value(without).unwrap();
        let refused = files(&version, "server.jar", Path::new("s")).unwrap_err();
        let words = "Minecraft 1.21.1 has no server download.";
        assert_eq!(refused.sentence(), words);
    }

    #[test]
    fn a_start_has_its_memory_and_the_log4j_fix_before_the_jar() {
        let runs = Runs {
            java: PathBuf::from("java"),
            log4j: Some("-Dfix".to_owned()),
            start: Start::Jar("server.jar".to_owned()),
            game_jar: "server.jar".to_owned(),
        };
        let command = runs.start(&["-Xmx1M".to_owned()], Path::new("s"));
        let command = command.unwrap();
        assert_eq!(
            command.args,
            ["-Xmx1M", "-Dfix", "-jar", "server.jar", "nogui"]
        );
        assert_eq!(command.cwd, Path::new("s"));
    }
}
