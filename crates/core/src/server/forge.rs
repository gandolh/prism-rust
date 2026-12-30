//! Servers with Forge or NeoForge. Neither gives out a server: the installer's programs make one in the
//! server's own folder, on the game's Java, and the argument files they leave there start it.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use serde::Deserialize;
use serde_json::json;
use zip::ZipArchive;
use zip::result::ZipError;

use super::loaders::check_version;
use super::model::FILE;
use super::store::blocking;
use super::{Log4jFix, Runs, Start, console_java, files};
use crate::error::{Error, ErrorKind};
use crate::fs::{remove_retry, write_atomic};
use crate::install::libraries::{LibraryFile, from_name};
use crate::java;
use crate::loader::forge::installer::{Installer, Libraries, side_name};
use crate::loader::forge::processors::{Setup, installer, path_in, replace_tokens};
use crate::loader::{LoaderKind, Side};
use crate::meta::rules::{Features, RuleContext};
use crate::meta::version::{Library, Version};
use crate::net::client::Client;
use crate::net::download::{DownloadItem, DownloadOptions, Verify, download};
use crate::paths::DataPaths;
use crate::platform::{Os, Platform, os_version};
use crate::task::{JobContext, Stage};

/// Says that the programs are done, and what they made.
const MARKER: &str = "processors-server.toml";
/// Java reads these arguments first. The installer brings the file, and the player may add to it.
const USER_ARGS: &str = "user_jvm_args.txt";
/// Around the launcher's own lines in that file.
const BEGIN: &str = "# prism-rust begin";
const END: &str = "# prism-rust end";
/// The entry of the installer that says how to install.
const PROFILE: &str = "install_profile.json";
/// The program that takes files out of the installer, which names each one and its place.
const EXTRACTS: &str = "EXTRACT_FILES";
/// Where the game's own jar goes when the installer doesn't say.
const USUAL_GAME_JAR: &str = "{ROOT}/minecraft_server.{MINECRAFT_VERSION}.jar";
/// In Mojang's jar since 1.18: the libraries inside it, a line each.
const BUNDLED: &str = "META-INF/libraries.list";
/// What is the player's in a server's folder, whatever an installer says.
const THE_PLAYERS: [&str; 3] = [FILE, "eula.txt", "world"];

/// What the installer says for a server alone.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ServerProfile {
    /// None in the oldest kind.
    spec: Option<u64>,
    /// The Maven name of a jar that goes in the server's folder itself.
    pub(super) path: Option<String>,
    server_jar_path: Option<String>,
}

/// Everything an install does, known before it writes anything. Places are in the server's folder,
/// with `/`.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Plan {
    /// Where Mojang's jar goes.
    pub(super) game_jar: String,
    /// A jar that the installer brings along: its entry there, and its place.
    pub(super) own_jar: Option<(String, String)>,
    /// What the programs take out of the installer: the entry and its place.
    pub(super) extracted: Vec<(String, String)>,
    /// The one of those that a start can't do without, in the libraries folder.
    pub(super) args_file: Option<String>,
    pub(super) start: Start,
}

/// What an install works with.
struct Work<'a> {
    plan: &'a Plan,
    installer: Arc<Installer>,
    /// Mojang's.
    files: Vec<DownloadItem>,
    java: &'a Path,
    /// What that Java was built for.
    platform: Platform,
    /// The server's own folder.
    folder: &'a Path,
    client: &'a Client,
    options: DownloadOptions,
    ctx: &'a JobContext,
}

/// Makes the server's files and its Java be there and right. What is there already is only checked,
/// with no network. A failed install takes back what it wrote.
pub(super) async fn prepare_forge_server(
    (kind, own): (LoaderKind, &str),
    version: &Version,
    folder: &Path,
    paths: &DataPaths,
    client: &Client,
    ctx: &JobContext,
) -> Result<Runs, Error> {
    check_version(kind, own)?;
    // Java can't read Windows' `\\?\` paths.
    let paths = &DataPaths {
        root: dunce::simplified(&paths.root).to_owned(),
        ..paths.clone()
    };
    // First, because the programs run on it.
    let java = java::ensure(version, Platform::current()?, paths, client, ctx).await?;
    let mut options = DownloadOptions::new(paths, 4);
    options.stage = Stage::PreparingLoader(kind.name());
    let installer = installer(kind, own, &version.id, client, &options, ctx).await;
    let installer = installer.map_err(|err| could_not(kind, err))?;
    let file = installer.file.clone();
    let profile = blocking(move || read_profile(&file)).await;
    let profile = profile.map_err(|err| could_not(kind, err))?;
    let plan = match profile.spec {
        Some(1) => plan(&installer, &profile, folder, Platform::current()?.os),
        // Spec 0, and the oldest kind.
        _ => return Err(no_server_yet()),
    };
    let plan = plan.map_err(|err| could_not(kind, err))?;
    let (files, log4j) = files(version, &plan.game_jar, folder)?;
    let own_java = console_java(&java.java);

    let named = plan.names(log4j);
    let work = Work {
        plan: &plan,
        installer,
        files,
        java: &own_java,
        platform: java.choice.runtime_platform,
        folder,
        client,
        options,
        ctx,
    };
    or_take_back(kind, folder, named, work.install()).await?;
    Ok(Runs {
        java: own_java,
        log4j: log4j.argument(),
        start: plan.start,
        game_jar: plan.game_jar,
    })
}

/// For an installer that makes its server in another way than this module does.
fn no_server_yet() -> Error {
    let words = "This Forge version can't make a server in this version of Prism Rust yet.";
    Error::new(ErrorKind::Unsupported, words)
}

/// Does `install`. When it fails, everything it wrote is gone again: these files, and whatever is new
/// or different in the libraries folder.
pub(super) async fn or_take_back(
    kind: LoaderKind,
    folder: &Path,
    named: Vec<String>,
    install: impl Future<Output = Result<(), Error>>,
) -> Result<(), Error> {
    let folder = folder.to_owned();
    let before = blocking(move || Before::look(folder, named)).await?;
    let Err(err) = install.await else {
        return Ok(());
    };
    if let Err(err) = blocking(move || before.bring_back()).await {
        tracing::warn!("an unfinished server's setup left files: {err}");
    }
    Err(could_not(kind, err))
}

/// The one copy of these words, for the app and the dev CLI.
fn could_not(kind: LoaderKind, err: Error) -> Error {
    if err.kind() == ErrorKind::Cancelled {
        return err;
    }
    let words = format!(
        "The {} server could not be set up. {} Nothing was changed in your world.",
        kind.name(),
        err.sentence()
    );
    Error::new(ErrorKind::Unsupported, words).with_source(err)
}

/// Blocks.
fn read_profile(installer: &Path) -> Result<ServerProfile, Error> {
    let bytes = entry(installer, PROFILE)?.ok_or_else(|| lacks(installer, PROFILE))?;
    serde_json::from_slice(&bytes)
        .map_err(|err| Error::new(ErrorKind::Corrupted, PROFILE).with_source(err))
}

/// For an installer with `spec: 1`.
fn plan(
    installer: &Installer,
    profile: &ServerProfile,
    folder: &Path,
    os: Os,
) -> Result<Plan, Error> {
    let game_jar = profile.server_jar_path.as_deref();
    let game_jar = place(game_jar.unwrap_or(USUAL_GAME_JAR), installer, folder)?;
    let own_jar = profile.path.as_deref().map(own_jar).transpose()?;
    let extracted = extracted(installer, folder)?;
    let args_file = args_file(&extracted, os)?.to_owned();
    Ok(Plan {
        start: Start::ArgumentFiles(start_args(&args_file)),
        game_jar,
        own_jar,
        extracted,
        args_file: Some(args_file),
    })
}

/// Java's arguments. The first file has the memory and what else the launcher says, from
/// [`write_user_args`].
fn start_args(args_file: &str) -> Vec<String> {
    vec![
        format!("@{USER_ARGS}"),
        format!("@{args_file}"),
        "nogui".to_owned(),
    ]
}

/// Where the programs put the file that starts a server on this system. Its place is what the
/// installer says and never looked for: a server whose loader has changed holds two such files.
fn args_file(extracted: &[(String, String)], os: Os) -> Result<&str, Error> {
    let wanted = match os {
        Os::Windows => "data/win_args.txt",
        Os::Linux | Os::MacOs => "data/unix_args.txt",
    };
    let found = extracted.iter().find(|(from, _)| from == wanted);
    let found = found.map(|(_, to)| to.as_str());
    // The marker names files in there alone.
    let found = found.filter(|to| to.starts_with("libraries/"));
    found.ok_or_else(|| {
        let what = format!("the installer puts {wanted} nowhere in libraries");
        Error::new(ErrorKind::Corrupted, what)
    })
}

/// Each file that the server's programs take out of the installer, and its place.
fn extracted(installer: &Installer, folder: &Path) -> Result<Vec<(String, String)>, Error> {
    let mut found = Vec::new();
    for processor in installer.profile.processors(Side::Server) {
        if !processor.args.iter().any(|arg| arg == EXTRACTS) {
            continue;
        }
        let after = |flag: &'static str| {
            let pairs = processor.args.windows(2);
            pairs.filter_map(move |pair| (pair[0] == flag).then_some(&pair[1]))
        };
        // The first `--to` belongs to the first `--from`, wherever the two are.
        for (from, to) in after("--from").zip(after("--to")) {
            let from = from.trim_start_matches('/').to_owned();
            found.push((from, place(to, installer, folder)?));
        }
    }
    Ok(found)
}

/// A path as the installer writes it, in the server's folder. One that leads out of the folder, or to
/// what is the player's, is refused.
fn place(text: &str, installer: &Installer, folder: &Path) -> Result<String, Error> {
    let written = |path: &Path| {
        let text = path.to_str().map(str::to_owned);
        text.ok_or_else(|| Error::new(ErrorKind::Other, path.display().to_string()))
    };
    let values = BTreeMap::from([
        ("ROOT".to_owned(), written(folder)?),
        (
            "LIBRARY_DIR".to_owned(),
            written(&folder.join("libraries"))?,
        ),
        (
            "MINECRAFT_VERSION".to_owned(),
            installer.profile.minecraft.clone(),
        ),
        ("SIDE".to_owned(), side_name(Side::Server).to_owned()),
    ]);
    let place = path_in(folder, Path::new(&replace_tokens(text, &values)?))?;
    let first = place.split('/').next().unwrap_or_default();
    if first.is_empty()
        || THE_PLAYERS
            .iter()
            .any(|own| own.eq_ignore_ascii_case(first))
    {
        let what = format!("the installer writes to {text}");
        return Err(Error::new(ErrorKind::Corrupted, what));
    }
    Ok(place)
}

/// The entry and the place of the jar with this Maven name.
pub(super) fn own_jar(name: &str) -> Result<(String, String), Error> {
    let library = Library::deserialize(json!({ "name": name }))
        .map_err(|err| Error::new(ErrorKind::Corrupted, name).with_source(err))?;
    let path = from_name(&library, None)?.path;
    let file = path.rsplit('/').next().unwrap_or(&path).to_owned();
    Ok((format!("maven/{path}"), file))
}

impl Plan {
    /// Every file that an install writes by its name. The rest of what it writes is in the libraries
    /// folder.
    fn names(&self, log4j: Log4jFix) -> Vec<String> {
        let mut named = vec![MARKER.to_owned(), self.game_jar.clone()];
        if let Log4jFix::ConfigFile { name, .. } = log4j {
            named.push(name.to_owned());
        }
        let brought = self.own_jar.iter().chain(&self.extracted);
        named.extend(brought.map(|(_, to)| to.clone()));
        named
    }
}

impl Work<'_> {
    /// Does what is missing.
    async fn install(self) -> Result<(), Error> {
        let Self {
            plan, installer, ..
        } = self;
        if let Some((from, to)) = plan.own_jar.clone() {
            let (file, to) = (installer.file.clone(), inside(self.folder, &to));
            blocking(move || put_own_jar(&file, &from, &to)).await?;
        }
        download(self.client, self.files, &self.options, self.ctx).await?;
        let rule_ctx = RuleContext {
            platform: self.platform,
            os_version: os_version(),
            features: Features::default(),
        };
        let folder = self.folder.join("libraries");
        let wanted = Libraries {
            side: Side::Server,
            rule_ctx: &rule_ctx,
            folder: &folder,
        };
        let put = wanted.put(&installer, self.client, &self.options, self.ctx);
        let mut libraries = put.await?;
        // Those that nobody has are the player's patched game, which no program of a server makes. In
        // their place goes what the programs make and the installer's own values don't name, so that
        // the marker knows it.
        let game_jar = inside(self.folder, &plan.game_jar);
        let args_file = plan.args_file.as_deref();
        let args_file = args_file.and_then(|file| file.strip_prefix("libraries/"));
        let mut made: BTreeSet<String> = args_file.map(str::to_owned).into_iter().collect();
        if unpacks_libraries(&installer) {
            let jar = game_jar.clone();
            made.extend(blocking(move || bundled(&jar)).await?);
        }
        made.retain(|path| !libraries.brought.contains(&inside(&folder, path)));
        let as_made = |path| LibraryFile {
            path,
            url: None,
            sha1: None,
            size: None,
        };
        libraries.unlisted = made.into_iter().map(as_made).collect();
        let log = format!("{}-server.log", installer.version.id);
        let setup = Setup {
            side: Side::Server,
            java: self.java.to_owned(),
            minecraft_jar: game_jar,
            root: self.folder.to_owned(),
            marker: self.folder.join(MARKER),
            // Outside the server's folder, which goes when a new server can't be made.
            log: self.options.paths.logs().join(log),
            libraries,
            stage: self.options.stage,
            installer,
        };
        setup.run(Verify::Quick, self.client, self.ctx).await
    }
}

/// Whether the server's programs unpack the libraries in Mojang's jar: Forge's and NeoForge's older
/// ones with a task of its own, and NeoForge's newer ones on the way.
fn unpacks_libraries(installer: &Installer) -> bool {
    let processors = installer.profile.processors(Side::Server);
    processors.iter().any(|processor| {
        let has = |wanted: &str| processor.args.iter().any(|arg| arg == wanted);
        has("BUNDLER_EXTRACT") && has("--libraries") || has("--extract-libraries-to")
    })
}

/// Where the libraries in Mojang's jar go, in the libraries folder. Blocks.
fn bundled(game_jar: &Path) -> Result<Vec<String>, Error> {
    let Some(list) = entry(game_jar, BUNDLED)? else {
        return Ok(Vec::new());
    };
    let damaged = || lacks(game_jar, BUNDLED);
    let list = String::from_utf8(list).map_err(|_| damaged())?;
    let mut paths = Vec::new();
    for line in list.lines().filter(|line| !line.is_empty()) {
        // Its SHA-256, its name and its path.
        let path = line.split('\t').nth(2).ok_or_else(damaged)?;
        let libraries = Path::new("libraries");
        paths.push(path_in(libraries, &inside(libraries, path))?);
    }
    Ok(paths)
}

/// Blocks.
fn put_own_jar(installer: &Path, from: &str, to: &Path) -> Result<(), Error> {
    let jar = entry(installer, from)?.ok_or_else(|| lacks(installer, from))?;
    if to.symlink_metadata().is_ok() {
        if fs::read(to).is_ok_and(|there| there == jar) {
            return Ok(());
        }
        // Without this it would stay beside the new one, as its `.bak`.
        remove_retry(to)?;
    }
    write_atomic(to, &jar)
}

/// The bytes of an entry, or `None` when the jar has no such entry. Blocks.
fn entry(jar: &Path, name: &str) -> Result<Option<Vec<u8>>, Error> {
    let opened = File::open(jar).map_err(|err| Error::io(jar, err))?;
    let broken = |err: ZipError| match err {
        ZipError::Io(err) => Error::io(jar, err),
        err => Error::new(ErrorKind::Corrupted, jar.display().to_string()).with_source(err),
    };
    let mut archive = ZipArchive::new(opened).map_err(broken)?;
    let mut entry = match archive.by_name(name) {
        Err(ZipError::FileNotFound) => return Ok(None),
        entry => entry.map_err(broken)?,
    };
    let mut bytes = Vec::new();
    // A wrong sum is an error here.
    entry.read_to_end(&mut bytes).map_err(|err| {
        let what = format!("{name} in {}", jar.display());
        Error::new(ErrorKind::Corrupted, what).with_source(err)
    })?;
    Ok(Some(bytes))
}

fn lacks(jar: &Path, name: &str) -> Error {
    let what = format!("{} has no good {name}", jar.display());
    Error::new(ErrorKind::Corrupted, what)
}

/// `path` has `/` between its parts.
fn inside(folder: &Path, path: &str) -> PathBuf {
    path.split('/')
        .fold(folder.to_owned(), |place, part| place.join(part))
}

/// Puts Java's arguments of this start in the file that Java reads first, at its end, where they win
/// over what the player wrote. Every other line stays as it is. Blocks.
pub(super) fn write_user_args(folder: &Path, args: &[String]) -> Result<(), Error> {
    let file = folder.join(USER_ARGS);
    let there = match fs::read(&file) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Vec::new(),
        there => there.map_err(|err| Error::io(&file, err))?,
    };
    let wanted = with_own_lines(&there, args);
    if wanted == there {
        return Ok(());
    }
    write_atomic(&file, &wanted)
}

/// As bytes, because the player's lines may be in any encoding.
fn with_own_lines(text: &[u8], args: &[String]) -> Vec<u8> {
    let lines: Vec<&[u8]> = text.split_inclusive(|byte| *byte == b'\n').collect();
    let is = |line: &[u8], marker: &str| line.trim_ascii() == marker.as_bytes();
    let mut kept = Vec::with_capacity(text.len());
    let mut place = 0;
    while let Some(line) = lines.get(place) {
        if is(line, BEGIN) {
            // Without its end, nobody knows which of the lines after it are ours.
            let end = lines[place..].iter().position(|line| is(line, END));
            place += end.unwrap_or_default();
        } else if !is(line, END) {
            kept.extend_from_slice(line);
        }
        place += 1;
    }
    if kept.last().is_some_and(|last| *last != b'\n') {
        kept.push(b'\n');
    }
    for line in [BEGIN]
        .into_iter()
        .chain(args.iter().map(String::as_str))
        .chain([END])
    {
        kept.extend_from_slice(line.as_bytes());
        kept.push(b'\n');
    }
    kept
}

/// What there is, where an install writes. By this a failed one takes back what it wrote, and nothing
/// else in the folder is ever looked at: the world, the mods and the settings are not its own.
struct Before {
    folder: PathBuf,
    /// The files it writes by name. The rest of what it writes is in the libraries folder.
    named: Vec<String>,
    found: Found,
}

#[derive(Default)]
struct Found {
    files: HashMap<PathBuf, Facts>,
    folders: BTreeSet<PathBuf>,
}

/// Another size or time is another file.
type Facts = (u64, Option<SystemTime>);

impl Before {
    fn look(folder: PathBuf, named: Vec<String>) -> Result<Self, Error> {
        let mut found = Found::default();
        found.look_in(&folder.join("libraries"))?;
        for file in &named {
            let file = inside(&folder, file);
            if let Some(facts) = facts(&file) {
                found.files.insert(file, facts);
            }
        }
        Ok(Self {
            folder,
            named,
            found,
        })
    }

    fn bring_back(self) -> Result<(), Error> {
        let Self {
            folder,
            named,
            found: before,
        } = self;
        let now = Self::look(folder, named)?.found;
        let written = |(file, facts): &(&PathBuf, &Facts)| before.files.get(*file) != Some(*facts);
        for (file, _) in now.files.iter().filter(written) {
            if let Err(err) = remove_retry(file) {
                tracing::warn!("a file of an unfinished server's setup stays: {err}");
            }
        }
        // What is inside a folder comes after it. One that isn't empty stays.
        let is_new = |folder: &&PathBuf| !before.folders.contains(*folder);
        for folder in now.folders.iter().rev().filter(is_new) {
            let _ = fs::remove_dir(folder);
        }
        Ok(())
    }
}

impl Found {
    /// Everything in there. A link is a file here, and never followed.
    fn look_in(&mut self, folder: &Path) -> Result<(), Error> {
        let entries = match fs::read_dir(folder) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            entries => entries.map_err(|err| Error::io(folder, err))?,
        };
        self.folders.insert(folder.to_owned());
        for entry in entries {
            let entry = entry.map_err(|err| Error::io(folder, err))?;
            let path = entry.path();
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                self.look_in(&path)?;
            } else if let Some(facts) = facts(&path) {
                self.files.insert(path, facts);
            }
        }
        Ok(())
    }
}

/// `None` for what isn't there, and for a folder: only files are ever taken back.
fn facts(file: &Path) -> Option<Facts> {
    let metadata = file.symlink_metadata().ok()?;
    (!metadata.is_dir()).then(|| (metadata.len(), metadata.modified().ok()))
}

#[cfg(test)]
mod tests;
