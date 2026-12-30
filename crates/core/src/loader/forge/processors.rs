//! The programs an installer has us run, which make the files no server gives out: the game's jar with
//! the loader's changes in it, above all. They run on the game's own Java, one after the other. A
//! marker says that they are done and what they made.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use reqwest::Method;
use serde::{Deserialize, Serialize};
use tempfile::TempDir;
use tokio::process::Command;
use tokio::sync::Mutex;

use super::installer::{
    Installer, Processor, Sources, artifact_path, entry, inside, is_right, make_parent, open,
    place, sha1_of, side_name,
};
use super::{Maker, cancelled, or_cancelled, versions};
use crate::error::{Error, ErrorKind};
use crate::fs::{remove_retry, write_atomic};
use crate::install::libraries::LibraryFile;
use crate::loader::{LoaderKind, Side};
use crate::meta::cache::blocking;
use crate::net::client::{Client, kind_of};
use crate::net::download::{DownloadOptions, Hash, Verify};
use crate::task::{JobContext, Stage};

/// Without it Windows opens a console window for a console program.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Java reads its own options from these, and they may be another program's.
const CLEARED_VARIABLES: [&str; 3] = ["JAVA_TOOL_OPTIONS", "JDK_JAVA_OPTIONS", "_JAVA_OPTIONS"];
/// The task that downloads Mojang's names for the game's code by itself.
const DOWNLOADS: &str = "DOWNLOAD_MOJMAPS";

/// Held while processors run, whatever they are for: installers for one version of the game write
/// some files to the same places.
static TURN: Mutex<()> = Mutex::const_new(());

/// One side's processors of an installer, and all they need.
pub(crate) struct Setup {
    pub(crate) installer: Arc<Installer>,
    pub(crate) side: Side,
    pub(crate) java: PathBuf,
    /// The game's own, for this side.
    pub(crate) minecraft_jar: PathBuf,
    /// The folder they run in. Its `libraries` folder holds their jars and gets what they make.
    pub(crate) root: PathBuf,
    /// The file that says they are done.
    pub(crate) marker: PathBuf,
    /// What they print.
    pub(crate) log: PathBuf,
    pub(crate) libraries: Sources,
    /// What the job says it is doing while they run.
    pub(crate) stage: Stage,
}

/// A version's installer, for a server. It is the one a player's install keeps in the data folder, and
/// is downloaded to there when it is missing.
pub(crate) async fn installer(
    kind: LoaderKind,
    version: &str,
    game: &str,
    client: &Client,
    options: &DownloadOptions,
    job_ctx: &JobContext,
) -> Result<Arc<Installer>, Error> {
    let maker = Maker::of(kind).ok_or_else(|| {
        let what = format!("{} has no installer", kind.name());
        Error::new(ErrorKind::Other, what)
    })?;
    let paths = &options.paths;
    let artifact = versions::artifact(maker, version, game, client, paths);
    let artifact = or_cancelled(job_ctx, artifact).await?;
    let place = place(maker, &artifact, paths)?;
    let installer = place.fetch(client, options, job_ctx).await?;
    let installer = installer.ok_or_else(|| versions::no_installer(maker, version, game))?;
    installer.check_game(game)?;
    Ok(Arc::new(installer))
}

/// What the marker file holds.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Marker {
    format_version: u32,
    /// The installer's SHA-1.
    installer: String,
    side: String,
    files: Vec<Made>,
}

/// A file as the processors left it.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Made {
    /// In the libraries folder, with `/`.
    path: String,
    size: u64,
    /// In nanoseconds since 1970. Without one the file is hashed at every look.
    mtime: Option<i64>,
    sha1: String,
}

/// Everything that is known before the first one runs.
struct Plan {
    steps: Vec<Step>,
    /// Every file they make, and what it has to hash to where the installer says so.
    made: BTreeMap<PathBuf, Option<Hash>>,
    /// Holds files from the installer, for as long as the steps need them.
    _temp: TempDir,
}

struct Step {
    /// The processor's jar, as the installer names it.
    name: String,
    args: Vec<OsString>,
    outputs: Vec<(PathBuf, Hash)>,
}

impl Setup {
    /// Runs the processors unless the marker says that they are done. After a failure nothing they
    /// made is left, and the next time starts over.
    pub(crate) async fn run(
        self,
        verify: Verify,
        client: &Client,
        job_ctx: &JobContext,
    ) -> Result<(), Error> {
        let this = Arc::new(self);
        if this.installer.profile.processors(this.side).is_empty() {
            return this.check_nothing_is_missing();
        }
        if this.is_done(verify).await? {
            return Ok(());
        }
        let _turn = or_cancelled(job_ctx, async { Ok(TURN.lock().await) }).await?;
        // Whoever had the turn before may have been making the file that was missing or changed.
        if this.is_done(verify).await? {
            return Ok(());
        }
        job_ctx.start_stage(this.stage, 0, 0);
        let own = Arc::clone(&this);
        let plan = blocking(move || {
            // It stops being true with the first program.
            delete(&own.marker)?;
            let plan = own.plan()?;
            own.clear(&plan)?;
            own.start_log()?;
            Ok(Arc::new(plan))
        })
        .await?;
        let done = this.run_steps(&plan, client, job_ctx).await;
        let own = Arc::clone(&this);
        blocking(move || {
            let done = done.and_then(|()| own.write_marker(&plan));
            if done.is_err() {
                own.forget(&plan);
            }
            done
        })
        .await
    }

    /// For a side without processors, where nothing would make a library that no server has.
    fn check_nothing_is_missing(&self) -> Result<(), Error> {
        let missing = |file: &&LibraryFile| !inside(&self.folder(), &file.path).is_file();
        match self.libraries.unlisted.iter().find(missing) {
            Some(file) => Err(Error::new(ErrorKind::Corrupted, file.path.clone())),
            None => Ok(()),
        }
    }

    /// The libraries folder.
    fn folder(&self) -> PathBuf {
        self.root.join("libraries")
    }

    async fn is_done(self: &Arc<Self>, verify: Verify) -> Result<bool, Error> {
        let this = Arc::clone(self);
        blocking(move || this.holds(verify)).await
    }

    /// Whether the marker is this installer's and every file is as it says. One whose time alone has
    /// changed is hashed: another installer makes some of the same files again, with the same bytes.
    fn holds(&self, verify: Verify) -> Result<bool, Error> {
        let Ok(text) = fs::read_to_string(&self.marker) else {
            return Ok(false);
        };
        let Ok(mut marker) = toml::from_str::<Marker>(&text) else {
            return Ok(false);
        };
        let installer = self.installer.sha1.to_string();
        if marker.installer != installer || marker.side != side_name(self.side) {
            return Ok(false);
        }
        let libraries = self.folder();
        let mut is_newer = false;
        for made in &mut marker.files {
            let file = inside(&libraries, &made.path);
            let Ok(metadata) = fs::metadata(&file) else {
                return Ok(false);
            };
            if metadata.len() != made.size {
                return Ok(false);
            }
            let mtime = mtime(&metadata);
            let is_same = mtime.is_some() && mtime == made.mtime;
            if is_same && verify == Verify::Quick {
                continue;
            }
            if sha1_of(&file)?.to_string() != made.sha1 {
                return Ok(false);
            }
            is_newer |= !is_same;
            made.mtime = mtime;
        }
        if is_newer {
            self.save(&marker)?;
        }
        Ok(true)
    }

    /// Resolves every step, so that one that can't run is known before any does.
    fn plan(&self) -> Result<Plan, Error> {
        let profile = &self.installer.profile;
        let processors = profile.processors(self.side);
        let libraries = self.folder();
        let temp = tempfile::Builder::new()
            .prefix("processors-")
            .tempdir_in(&self.root)
            .map_err(|err| Error::io(&self.root, err))?;
        let values = self.values(&libraries, temp.path())?;

        let mut steps = Vec::with_capacity(processors.len());
        let mut made = BTreeMap::new();
        for processor in &processors {
            let step = step(processor, &values, &libraries)?;
            for (file, sha1) in &step.outputs {
                made.insert(file.clone(), Some(*sha1));
            }
            steps.push(step);
        }
        for file in &self.libraries.unlisted {
            let sha1 = made.entry(inside(&libraries, &file.path)).or_default();
            *sha1 = sha1.or(file.sha1);
        }
        // Some values are for the other side's processors alone, and nothing makes those files here.
        let is_named = |key: &str| {
            let token = format!("{{{key}}}");
            let mut args = processors.iter().flat_map(|processor| &processor.args);
            args.any(|arg| arg.contains(&token))
        };
        for (key, value) in &profile.data {
            if let Some(name) = artifact_in(value.on(self.side))
                && is_named(key)
            {
                let file = inside(&libraries, &artifact_path(name)?);
                if !self.libraries.brought.contains(&file) {
                    made.entry(file).or_default();
                }
            }
        }
        Ok(Plan {
            steps,
            made,
            _temp: temp,
        })
    }

    /// The installer's values for this side, and the ones that every installer counts on.
    fn values(&self, libraries: &Path, temp: &Path) -> Result<BTreeMap<String, String>, Error> {
        let mut values = BTreeMap::new();
        let mut jar = open(&self.installer.file)?;
        for (key, value) in &self.installer.profile.data {
            let value = value.on(self.side);
            let value = if let Some(name) = artifact_in(value) {
                text_of(&inside(libraries, &artifact_path(name)?))?
            } else if let Some(text) = between(value, '\'', '\'') {
                text.to_owned()
            } else {
                let bytes = entry(&mut jar, &self.installer.file, value)?;
                let name = value.rsplit('/').next().unwrap_or(value);
                let file = temp.join(key).join(name);
                make_parent(&file)?;
                fs::write(&file, bytes).map_err(|err| Error::io(&file, err))?;
                text_of(&file)?
            };
            values.insert(key.clone(), value);
        }
        for (key, value) in [
            ("SIDE", side_name(self.side).to_owned()),
            ("MINECRAFT_JAR", text_of(&self.minecraft_jar)?),
            (
                "MINECRAFT_VERSION",
                self.installer.profile.minecraft.clone(),
            ),
            ("ROOT", text_of(&self.root)?),
            ("INSTALLER", text_of(&self.installer.file)?),
            ("LIBRARY_DIR", text_of(libraries)?),
        ] {
            values.insert(key.to_owned(), value);
        }
        Ok(values)
    }

    /// Deletes what an earlier run left, but for the files that are known to be right: a program that
    /// writes over a file would change it for a game that has it open. The folders are made, because
    /// not every program makes its own.
    fn clear(&self, plan: &Plan) -> Result<(), Error> {
        for (file, sha1) in &plan.made {
            if !sha1.is_some_and(|sha1| is_right(file, sha1)) {
                delete(file)?;
            }
            make_parent(file)?;
        }
        Ok(())
    }

    fn start_log(&self) -> Result<(), Error> {
        make_parent(&self.log)?;
        let first = format!(
            "{} with {}\nThe installer's SHA-1 is {}.\n",
            self.installer.version.id,
            self.java.display(),
            self.installer.sha1
        );
        fs::write(&self.log, first).map_err(|err| Error::io(&self.log, err))
    }

    async fn run_steps(
        self: &Arc<Self>,
        plan: &Arc<Plan>,
        client: &Client,
        job_ctx: &JobContext,
    ) -> Result<(), Error> {
        for place in 0..plan.steps.len() {
            if job_ctx.cancel.is_cancelled() {
                return Err(cancelled());
            }
            let (this, own) = (Arc::clone(self), Arc::clone(plan));
            let Some(log) = blocking(move || this.before(&own, place)).await? else {
                continue;
            };
            let status = self.spawn(&plan.steps[place], log, job_ctx).await?;
            let (this, own) = (Arc::clone(self), Arc::clone(plan));
            blocking(move || this.after(&own, place, status)).await?;
            if status.success() {
                continue;
            }
            let downloads = plan.steps[place].args.iter().any(|arg| arg == DOWNLOADS);
            return Err(if downloads && is_offline(client).await {
                self.needs_internet()
            } else {
                self.failed(place + 1, plan.steps.len(), status)
            });
        }
        Ok(())
    }

    /// The log, open for the program. `None` when all it makes is there already.
    fn before(&self, plan: &Plan, place: usize) -> Result<Option<File>, Error> {
        let step = &plan.steps[place];
        let mut log = self.open_log()?;
        let number = format!("Step {} of {}", place + 1, plan.steps.len());
        let outputs = &step.outputs;
        let is_there =
            !outputs.is_empty() && outputs.iter().all(|(file, sha1)| is_right(file, *sha1));
        let what = if is_there {
            format!(
                "\n{number}: {}\n{number} was skipped: its files are there.\n",
                step.name
            )
        } else {
            format!("\n{number}: {}\n{:?}\n", step.name, step.args)
        };
        log.write_all(what.as_bytes())
            .map_err(|err| Error::io(&self.log, err))?;
        if is_there {
            return Ok(None);
        }
        for (file, _) in outputs {
            delete(file)?;
        }
        Ok(Some(log))
    }

    async fn spawn(
        &self,
        step: &Step,
        log: File,
        job_ctx: &JobContext,
    ) -> Result<ExitStatus, Error> {
        let errors = log.try_clone().map_err(|err| Error::io(&self.log, err))?;
        let mut command = Command::new(&self.java);
        command
            .args(&step.args)
            .current_dir(&self.root)
            .stdin(Stdio::null())
            .stdout(log)
            .stderr(errors)
            .kill_on_drop(true);
        for name in CLEARED_VARIABLES {
            command.env_remove(name);
        }
        #[cfg(windows)]
        command.creation_flags(CREATE_NO_WINDOW);
        let failed = |err| Error::io(&self.java, err);
        let mut child = command.spawn().map_err(failed)?;
        tokio::select! {
            status = child.wait() => status.map_err(failed),
            () = job_ctx.cancel.cancelled() => {
                // Waited for, because what it made is deleted next.
                child.kill().await.map_err(failed)?;
                Err(cancelled())
            }
        }
    }

    /// Says in the log how a step ended, and checks what it made.
    fn after(&self, plan: &Plan, place: usize, status: ExitStatus) -> Result<(), Error> {
        let step = &plan.steps[place];
        let mut log = self.open_log()?;
        let number = format!("Step {} of {}", place + 1, plan.steps.len());
        writeln!(log, "{number} ended: {status}").map_err(|err| Error::io(&self.log, err))?;
        if !status.success() {
            return Ok(());
        }
        for (file, sha1) in &step.outputs {
            if !is_right(file, *sha1) {
                return Err(self.wrong_file(file));
            }
        }
        Ok(())
    }

    fn open_log(&self) -> Result<File, Error> {
        let opened = OpenOptions::new().append(true).open(&self.log);
        opened.map_err(|err| Error::io(&self.log, err))
    }

    /// Looks at every file once more and writes down what there is.
    fn write_marker(&self, plan: &Plan) -> Result<(), Error> {
        let libraries = self.folder();
        let mut files = Vec::with_capacity(plan.made.len());
        for (file, expected) in &plan.made {
            let Ok(metadata) = fs::metadata(file) else {
                return Err(self.wrong_file(file));
            };
            let sha1 = sha1_of(file)?;
            if expected.is_some_and(|expected| expected != sha1) {
                return Err(self.wrong_file(file));
            }
            files.push(Made {
                path: path_in(&libraries, file)?,
                size: metadata.len(),
                mtime: mtime(&metadata),
                sha1: sha1.to_string(),
            });
        }
        self.save(&Marker {
            format_version: 1,
            installer: self.installer.sha1.to_string(),
            side: side_name(self.side).to_owned(),
            files,
        })
    }

    fn save(&self, marker: &Marker) -> Result<(), Error> {
        let text = toml::to_string(marker).map_err(|err| {
            Error::new(ErrorKind::Other, self.marker.display().to_string()).with_source(err)
        })?;
        make_parent(&self.marker)?;
        write_atomic(&self.marker, text.as_bytes())
    }

    /// After a failure. A file that stays can't be taken for a good one: there is no marker.
    fn forget(&self, plan: &Plan) {
        for file in plan.made.keys().chain([&self.marker]) {
            if let Err(err) = delete(file) {
                tracing::warn!("a file of an unfinished setup stays: {err}");
            }
        }
    }

    fn failed(&self, step: usize, steps: usize, status: ExitStatus) -> Error {
        let (name, log) = (self.installer.maker.name(), self.log.display());
        tracing::warn!("step {step} of {steps} of {name}'s setup ended with {status}");
        Error::new(
            ErrorKind::Unsupported,
            format!("Setting up {name} failed at step {step} of {steps}. Details are in {log}."),
        )
    }

    fn needs_internet(&self) -> Error {
        let name = self.installer.maker.name();
        let words = match self.side {
            Side::Client => format!(
                "Setting up {name} needs the internet once: it downloads Mojang's mappings."
            ),
            Side::Server => format!(
                "This {name} version needs a network connection to finish setting up the server."
            ),
        };
        Error::new(ErrorKind::Unsupported, words)
    }

    fn wrong_file(&self, file: &Path) -> Error {
        let name = self.installer.maker.name();
        tracing::warn!("{name}'s setup made {} wrong or not at all", file.display());
        Error::new(
            ErrorKind::Unsupported,
            format!(
                "{name}'s setup made a file that doesn't match its checksum. It runs again next time."
            ),
        )
    }
}

/// One try, to tell a failed download from any other failure.
async fn is_offline(client: &Client) -> bool {
    let Ok(request) = client.request(Method::HEAD, &client.endpoints().piston_meta) else {
        return false;
    };
    let answer = request.send().await;
    answer.is_err_and(|err| kind_of(&err) == ErrorKind::Offline)
}

fn step(
    processor: &Processor,
    values: &BTreeMap<String, String>,
    libraries: &Path,
) -> Result<Step, Error> {
    let artifact = |name: &str| Ok::<_, Error>(inside(libraries, &artifact_path(name)?));
    let jar = artifact(&processor.jar)?;
    let mut classpath = vec![jar.clone()];
    for name in &processor.classpath {
        classpath.push(artifact(name)?);
    }
    if let Some(missing) = classpath.iter().find(|file| !file.is_file()) {
        let what = format!("{} needs {}", processor.jar, missing.display());
        return Err(Error::new(ErrorKind::Corrupted, what));
    }
    let joined = std::env::join_paths(&classpath)
        .map_err(|err| Error::new(ErrorKind::Other, processor.jar.clone()).with_source(err))?;
    let mut args = vec![OsString::from("-cp"), joined, main_class(&jar)?.into()];
    for arg in &processor.args {
        args.push(resolve(arg, values, libraries)?.into());
    }
    let mut outputs = Vec::with_capacity(processor.outputs.len());
    for (file, sha1) in &processor.outputs {
        let file = PathBuf::from(resolve(file, values, libraries)?);
        // The marker can only name files in there.
        path_in(libraries, &file)?;
        let sha1 = resolve(sha1, values, libraries)?;
        let sha1 = Hash::from_hex(&sha1).ok_or_else(|| bad_pattern(&sha1, "isn't a SHA-1"))?;
        outputs.push((file, sha1));
    }
    Ok(Step {
        name: processor.jar.clone(),
        args,
        outputs,
    })
}

/// An argument that is `[...]` as a whole is a file in the libraries folder.
fn resolve(
    text: &str,
    values: &BTreeMap<String, String>,
    libraries: &Path,
) -> Result<String, Error> {
    match artifact_in(text) {
        Some(name) => text_of(&inside(libraries, &artifact_path(name)?)),
        None => replace_tokens(text, values),
    }
}

/// `{KEY}` stands for a value, `'...'` for the text in it, and `\` keeps the character after it as it
/// is, inside the two as well.
pub(crate) fn replace_tokens(
    text: &str,
    values: &BTreeMap<String, String>,
) -> Result<String, Error> {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(char) = chars.next() {
        let end = match char {
            '\\' => {
                out.push(
                    chars
                        .next()
                        .ok_or_else(|| bad_pattern(text, "ends in \\"))?,
                );
                continue;
            }
            '{' => '}',
            '\'' => '\'',
            _ => {
                out.push(char);
                continue;
            }
        };
        let mut inner = String::new();
        loop {
            match chars.next() {
                Some('\\') => {
                    inner.push(
                        chars
                            .next()
                            .ok_or_else(|| bad_pattern(text, "ends in \\"))?,
                    );
                }
                Some(char) if char == end => break,
                Some(char) => inner.push(char),
                None => return Err(bad_pattern(text, "isn't closed")),
            }
        }
        if char == '\'' {
            out.push_str(&inner);
        } else {
            let value = values.get(&inner);
            out.push_str(value.ok_or_else(|| bad_pattern(text, "names a value there isn't"))?);
        }
    }
    Ok(out)
}

fn bad_pattern(text: &str, why: &str) -> Error {
    Error::new(
        ErrorKind::Corrupted,
        format!("{text:?} in the installer {why}"),
    )
}

/// The name in `[...]`.
fn artifact_in(value: &str) -> Option<&str> {
    between(value, '[', ']')
}

fn between(value: &str, start: char, end: char) -> Option<&str> {
    value.strip_prefix(start)?.strip_suffix(end)
}

/// The jar's `Main-Class`. A line of a manifest that starts with a space goes on with the one before.
fn main_class(jar: &Path) -> Result<String, Error> {
    const MANIFEST: &str = "META-INF/MANIFEST.MF";
    let bytes = entry(&mut open(jar)?, jar, MANIFEST)?;
    let found = main_class_in(&String::from_utf8_lossy(&bytes));
    found.ok_or_else(|| {
        let what = format!("{} names no Main-Class", jar.display());
        Error::new(ErrorKind::Corrupted, what)
    })
}

fn main_class_in(manifest: &str) -> Option<String> {
    let whole = manifest.replace("\r\n", "\n").replace("\n ", "");
    // After an empty line come the parts about single files.
    let main = whole.split("\n\n").next()?;
    let mut values = main.lines().filter_map(|line| line.split_once(':'));
    let (_, class) = values.find(|(name, _)| name.eq_ignore_ascii_case("Main-Class"))?;
    let class = class.trim();
    (!class.is_empty()).then(|| class.to_owned())
}

/// A path as an argument. Java reads its arguments as text.
fn text_of(path: &Path) -> Result<String, Error> {
    let text = path.to_str().map(str::to_owned);
    text.ok_or_else(|| Error::new(ErrorKind::Other, path.display().to_string()))
}

/// Where a file is in the libraries folder, or in any other, with `/`.
pub(crate) fn path_in(libraries: &Path, file: &Path) -> Result<String, Error> {
    let outside = || {
        let what = format!("{} isn't in {}", file.display(), libraries.display());
        Error::new(ErrorKind::Corrupted, what)
    };
    let inner = file.strip_prefix(libraries).map_err(|_| outside())?;
    let parts: Option<Vec<&str>> = inner.iter().map(|part| part.to_str()).collect();
    let parts = parts.filter(|parts| !parts.contains(&".."));
    Ok(parts.ok_or_else(outside)?.join("/"))
}

fn mtime(metadata: &Metadata) -> Option<i64> {
    let since = metadata.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    since.as_nanos().try_into().ok()
}

/// A file that isn't there is fine.
fn delete(file: &Path) -> Result<(), Error> {
    if file.symlink_metadata().is_ok() {
        remove_retry(file)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests;
