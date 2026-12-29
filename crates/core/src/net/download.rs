//! The download engine: many files at once, each checked before it gets its name. Every file is
//! hashed while it arrives and is renamed into place only once it is right, so whatever ends a job,
//! no half file is left where the launcher or the game would look for it.

use std::collections::{BTreeSet, HashMap};
use std::error::Error as StdError;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use reqwest::header::RANGE;
use reqwest::{Method, Response, StatusCode, Url};
use tempfile::NamedTempFile;
use tokio::sync::{Semaphore, watch};
use tokio::task::{JoinError, JoinSet};
use tokio_util::sync::CancellationToken;
use tracing::Instrument;

use super::client::{self, Client, RETRY_DELAYS, Refusal};
use super::files_cache::{self, FilesCache};
pub use super::verify::Hash;
use super::verify::{Checker, VerifyIndex};
use crate::error::{Error, ErrorKind};
use crate::fs::{remove_retry, rename_retry};
use crate::paths::DataPaths;
use crate::task::{JobContext, Progress, Stage};

const PART_LIFETIME: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// Bytes gathered before they are hashed and written, off the async workers.
const BATCH: usize = 256 * 1024;

/// One file to have. Build it with [`DownloadItem::new`] and the setters.
#[derive(Debug, Clone)]
pub struct DownloadItem {
    /// Tried in order.
    pub urls: Vec<Url>,
    /// Its folder is made if it's missing.
    pub dest: PathBuf,
    pub size: Option<u64>,
    /// Without one the file is accepted as it comes.
    pub hash: Option<Hash>,
    /// Mode 0755 on Unix.
    pub executable: bool,
    /// Taken from the files cache when it is there, and put there when it isn't: for a file that more
    /// than one installation may want. It needs a hash.
    pub use_files_cache: bool,
}

impl DownloadItem {
    pub fn new(urls: Vec<Url>, dest: impl Into<PathBuf>) -> Self {
        Self {
            urls,
            dest: dest.into(),
            size: None,
            hash: None,
            executable: false,
            use_files_cache: false,
        }
    }

    #[must_use]
    pub fn size(mut self, size: impl Into<Option<u64>>) -> Self {
        self.size = size.into();
        self
    }

    #[must_use]
    pub fn hash(mut self, hash: impl Into<Option<Hash>>) -> Self {
        self.hash = hash.into();
        self
    }

    #[must_use]
    pub fn executable(mut self, executable: bool) -> Self {
        self.executable = executable;
        self
    }

    #[must_use]
    pub fn use_files_cache(mut self, use_files_cache: bool) -> Self {
        self.use_files_cache = use_files_cache;
        self
    }
}

/// How much to trust the files that are already there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verify {
    /// A file that hasn't changed since it was last checked is right.
    Quick,
    /// "Repair": hashes every file again, and downloads again the ones that have no hash.
    Full,
}

#[derive(Debug, Clone)]
pub struct DownloadOptions {
    /// The verify index and the partial downloads live in its cache folder.
    pub paths: DataPaths,
    /// Files in flight, 1 to 16: `Settings::concurrent_downloads`.
    pub concurrency: u8,
    pub verify: Verify,
    /// What the job says it is doing while files arrive.
    pub stage: Stage,
    /// The waits between tries of one URL.
    pub retry_delays: Vec<Duration>,
    /// A file known to be larger than this survives a stop as a partial download.
    pub resume_threshold: u64,
}

impl DownloadOptions {
    pub fn new(paths: &DataPaths, concurrency: u8) -> Self {
        Self {
            paths: paths.clone(),
            concurrency,
            verify: Verify::Quick,
            stage: Stage::Downloading,
            retry_delays: RETRY_DELAYS.to_vec(),
            resume_threshold: 8 * 1024 * 1024,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DownloadReport {
    /// Every file asked for, once each.
    pub files_checked: u64,
    pub files_downloaded: u64,
    /// What came over the network, tries that failed included.
    pub bytes_downloaded: u64,
}

/// Makes every item's file exist and be right, downloading what is missing or damaged. The first
/// failure stops the rest. The files that were finished by then stay.
pub async fn download(
    client: &Client,
    items: Vec<DownloadItem>,
    options: &DownloadOptions,
    ctx: &JobContext,
) -> Result<DownloadReport, Error> {
    let engine = Arc::new(Engine {
        client: client.clone(),
        options: options.clone(),
        ctx: ctx.clone(),
        stop: ctx.cancel.child_token(),
    });
    let planner = Arc::clone(&engine);
    let (mut index, planned) = blocking(move || {
        let cache = &planner.options.paths.cache;
        let mut index = VerifyIndex::load(cache.join("verify-index.tsv"));
        let planned = planner.plan(items, &mut index);
        (index, planned)
    })
    .await?;
    let result = match planned {
        Ok(plan) => engine.run(plan, &mut index).await,
        Err(err) => Err(err),
    };
    // After a failure too: the files that did arrive needn't be hashed again.
    if let Err(err) = blocking(move || index.save()).await.flatten() {
        tracing::warn!(
            error = &err as &dyn StdError,
            "the verify index wasn't saved"
        );
    }
    result
}

struct Engine {
    client: Client,
    options: DownloadOptions,
    ctx: JobContext,
    /// Fired by the job's cancel, and by the first failure.
    stop: CancellationToken,
}

struct Plan {
    files_checked: u64,
    missing: Vec<DownloadItem>,
}

struct Downloaded {
    item: Arc<DownloadItem>,
    metadata: Metadata,
    bytes: u64,
    is_from_cache: bool,
}

/// Why one try of one URL gave no file.
enum Trouble {
    Refused(Refusal),
    /// The bytes that came aren't the file.
    Damaged(Error),
    /// No other try and no other URL will help.
    Fatal(Error),
}

impl From<Refusal> for Trouble {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

impl From<Error> for Trouble {
    fn from(err: Error) -> Self {
        Self::Fatal(err)
    }
}

impl Engine {
    /// Finds out which files are missing or damaged. Blocks.
    fn plan(&self, items: Vec<DownloadItem>, index: &mut VerifyIndex) -> Result<Plan, Error> {
        delete_old_parts(&self.options.paths.cache_partial());
        let items = one_per_file(items)?;
        let files_checked = items.len() as u64;
        self.ctx
            .start_stage(Stage::Verifying, files_checked, known_bytes(&items));
        let mut missing = Vec::new();
        for item in items {
            self.check_stop()?;
            let size = item.size.unwrap_or(0);
            if !self.is_there(&item, index)? {
                missing.push(item);
            }
            self.ctx.progress.send_modify(|progress| {
                progress.files_done += 1;
                progress.bytes_done += size;
            });
        }
        Ok(Plan {
            files_checked,
            missing,
        })
    }

    fn is_there(&self, item: &DownloadItem, index: &mut VerifyIndex) -> Result<bool, Error> {
        let dest = &item.dest;
        let metadata = match fs::metadata(dest) {
            Ok(metadata) => metadata,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(err) => return Err(Error::io(dest, err)),
        };
        if !metadata.is_file() || item.size.is_some_and(|size| size != metadata.len()) {
            return Ok(false);
        }
        let quick = self.options.verify == Verify::Quick;
        let right = match item.hash {
            None => quick,
            Some(hash) if quick && index.holds(dest, &metadata, hash) => true,
            Some(hash) => {
                let mut file = File::open(dest).map_err(|err| Error::io(dest, err))?;
                let mut checker = Checker::new(Some(hash));
                self.read_through(&mut file, dest, &mut checker)?;
                let right = checker.is_right(item.size);
                if right {
                    index.record(dest, &metadata, hash);
                }
                right
            }
        };
        if right && item.executable {
            // A crash can come between a file's rename and its mode.
            make_executable(dest)?;
        }
        Ok(right)
    }

    /// Feeds a file to `checker` through a fixed buffer. A big file takes seconds, so this looks at
    /// the stop token as it goes.
    fn read_through(
        &self,
        file: &mut File,
        path: &Path,
        checker: &mut Checker,
    ) -> Result<(), Error> {
        let mut buffer = vec![0; BATCH];
        loop {
            self.check_stop()?;
            match file.read(&mut buffer) {
                Ok(0) => return Ok(()),
                Ok(read) => checker.update(&buffer[..read]),
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) => return Err(Error::io(path, err)),
            }
        }
    }

    /// Downloads what the plan found missing. Every task has ended when this returns, so nothing
    /// touches a folder afterwards.
    async fn run(
        self: &Arc<Self>,
        plan: Plan,
        index: &mut VerifyIndex,
    ) -> Result<DownloadReport, Error> {
        let wanted = plan.missing.len() as u64;
        let mut outcome = Outcome {
            report: DownloadReport {
                files_checked: plan.files_checked,
                ..DownloadReport::default()
            },
            from_cache: 0,
            failure: None,
        };
        if wanted == 0 {
            return Ok(outcome.report);
        }
        self.ctx
            .start_stage(self.options.stage, wanted, known_bytes(&plan.missing));

        let permits = Arc::new(Semaphore::new(self.options.concurrency.clamp(1, 16).into()));
        let mut tasks = JoinSet::new();
        for item in plan.missing {
            // A task starts only when it may run, so thousands of files don't mean thousands of tasks.
            let free = self
                .stop
                .run_until_cancelled(Arc::clone(&permits).acquire_owned());
            let Some(Ok(permit)) = free.await else {
                break;
            };
            while let Some(done) = tasks.try_join_next() {
                outcome.add(done, index, &self.stop);
            }
            let engine = Arc::clone(self);
            let task = async move {
                let _permit = permit;
                engine.fetch(Arc::new(item)).await
            };
            tasks.spawn(task.in_current_span());
        }
        while let Some(done) = tasks.join_next().await {
            outcome.add(done, index, &self.stop);
        }

        if outcome.report.files_downloaded + outcome.from_cache == wanted {
            return Ok(outcome.report);
        }
        match outcome.failure {
            Some(err) if !self.ctx.cancel.is_cancelled() => Err(err),
            _ => Err(cancelled()),
        }
    }

    /// Gets one file from the files cache, or else from the first URL that has it.
    async fn fetch(self: &Arc<Self>, item: Arc<DownloadItem>) -> Result<Downloaded, Error> {
        let mut tally = Tally::new(&self.ctx.progress, item.size);
        if let Some(metadata) = self.take_from_cache(&item).await? {
            tally.start_from(metadata.len());
            self.ctx
                .progress
                .send_modify(|progress| progress.files_done += 1);
            return Ok(Downloaded {
                metadata,
                bytes: 0,
                is_from_cache: true,
                item,
            });
        }
        let part = self.claim_part(&item);
        let mut was_damaged = false;
        let mut last = None;
        for url in &item.urls {
            let mut delays = self.options.retry_delays.iter();
            loop {
                let trouble = match self.attempt(&item, url, part.as_ref(), &mut tally).await {
                    Ok(metadata) => {
                        self.keep_in_cache(&item).await?;
                        self.ctx
                            .progress
                            .send_modify(|progress| progress.files_done += 1);
                        return Ok(Downloaded {
                            metadata,
                            bytes: tally.received,
                            is_from_cache: false,
                            item,
                        });
                    }
                    Err(trouble) => trouble,
                };
                match trouble {
                    Trouble::Refused(Refusal::Again { error, after }) => {
                        let Some(delay) = delays.next() else {
                            last = Some(error);
                            break;
                        };
                        let pause = client::pause(*delay, after);
                        tracing::info!(
                            error = &error as &dyn StdError,
                            "trying again in {pause:?}"
                        );
                        self.unless_stopped(tokio::time::sleep(pause)).await?;
                    }
                    Trouble::Refused(Refusal::Final(error)) => {
                        tracing::info!(error = &error as &dyn StdError, "giving up on {url}");
                        last = Some(error);
                        break;
                    }
                    Trouble::Damaged(error) => {
                        discard(part.as_ref()).await;
                        if was_damaged {
                            return Err(error);
                        }
                        tracing::warn!(error = &error as &dyn StdError, "downloading once more");
                        was_damaged = true;
                    }
                    Trouble::Fatal(error) => {
                        if error.kind() == ErrorKind::DiskFull {
                            // Keeping it would keep the disk full.
                            discard(part.as_ref()).await;
                        }
                        return Err(error);
                    }
                }
            }
        }
        Err(last.unwrap_or_else(|| {
            let dest = item.dest.display();
            Error::new(ErrorKind::Other, format!("no URL to download {dest} from"))
        }))
    }

    /// Puts the cached copy in the file's place. `None` when there is none that is right, or when that
    /// fails: then it is downloaded.
    async fn take_from_cache(
        self: &Arc<Self>,
        item: &Arc<DownloadItem>,
    ) -> Result<Option<Metadata>, Error> {
        let Some(hash) = item.hash.filter(|_| item.use_files_cache) else {
            return Ok(None);
        };
        let (engine, item) = (Arc::clone(self), Arc::clone(item));
        blocking(move || {
            let entry = FilesCache::new(&engine.options.paths).entry(hash);
            let name = item.dest.file_name().unwrap_or_default().display();
            let Ok(mut file) = File::open(&entry) else {
                return Ok(None);
            };
            let mut checker = Checker::new(Some(hash));
            let read = engine.read_through(&mut file, &entry, &mut checker);
            drop(file);
            engine.check_stop()?;
            if read.is_err() || !checker.is_right(item.size) {
                tracing::warn!("the files cache holds a damaged {name}, so it is downloaded again");
                files_cache::forget(&entry);
                return Ok(None);
            }
            let put = files_cache::put(&entry, &item.dest);
            match put
                .and_then(|()| fs::metadata(&item.dest).map_err(|err| Error::io(&item.dest, err)))
            {
                Ok(metadata) => {
                    tracing::info!("{name} is taken from the files cache");
                    Ok(Some(metadata))
                }
                Err(err) => {
                    let error = &err as &dyn StdError;
                    tracing::warn!(error, "{name} can't be taken from the files cache");
                    Ok(None)
                }
            }
        })
        .await?
    }

    async fn keep_in_cache(&self, item: &Arc<DownloadItem>) -> Result<(), Error> {
        let Some(hash) = item.hash.filter(|_| item.use_files_cache) else {
            return Ok(());
        };
        let (cache, item) = (FilesCache::new(&self.options.paths), Arc::clone(item));
        blocking(move || cache.keep(&item.dest, hash)).await
    }

    /// A big file with a hash gets a partial download that outlives this job. While another download
    /// of the same bytes uses it, this one does without.
    fn claim_part(&self, item: &DownloadItem) -> Option<PartClaim> {
        let hash = item.hash?;
        let size = item.size?;
        let folder = self.options.paths.cache_partial();
        (size > self.options.resume_threshold)
            .then(|| PartClaim::take(folder.join(format!("{hash}.part"))))
            .flatten()
    }

    /// One try of one URL: the file is in place and right when this is `Ok`.
    async fn attempt(
        self: &Arc<Self>,
        item: &Arc<DownloadItem>,
        url: &Url,
        part: Option<&PartClaim>,
        tally: &mut Tally<'_>,
    ) -> Result<Metadata, Trouble> {
        let mut sink = match part {
            Some(part) => Some(self.open_part(part.0.clone(), item).await?),
            None => None,
        };
        let had = sink.as_ref().map_or(0, |sink| sink.checker.len());
        tally.start_from(had);
        if had > 0 && item.size == Some(had) {
            return finish(sink, Vec::new(), Arc::clone(item), url.clone()).await;
        }

        let mut response = self.ask(url, had).await?;
        let whole_file = response.status() == StatusCode::OK;
        let past_the_end = response.status() == StatusCode::RANGE_NOT_SATISFIABLE;
        if had > 0 && (whole_file || past_the_end) {
            tracing::info!("{url} doesn't resume: {}", response.status());
            if let Some(resumed) = sink {
                sink = Some(blocking(move || resumed.restart()).await??);
            }
            tally.start_from(0);
            if past_the_end {
                response = self.ask(url, 0).await?;
            }
        }
        let mut response = client::success(response)?;
        if item.size.is_none()
            && let Some(size) = response.content_length()
        {
            tally.expect(size);
        }

        let mut batch = Vec::new();
        while let Some(chunk) = self
            .unless_stopped(response.chunk())
            .await?
            .map_err(client::network_failure)?
        {
            tally.add(chunk.len() as u64);
            if item.size.is_some_and(|size| tally.done > size) {
                return Err(Trouble::Damaged(damaged(item, url, "it is too long")));
            }
            batch.extend_from_slice(&chunk);
            if batch.len() >= BATCH {
                let item = Arc::clone(item);
                // Waited for, so a slow disk slows the download instead of filling the memory.
                let written = blocking(move || {
                    let mut sink = sink.map_or_else(|| Sink::temp(&item), Ok)?;
                    sink.write(&batch)?;
                    batch.clear();
                    Ok::<_, Error>((sink, batch))
                });
                let (written, emptied) = written.await??;
                sink = Some(written);
                batch = emptied;
            }
        }
        finish(sink, batch, Arc::clone(item), url.clone()).await
    }

    async fn ask(&self, url: &Url, from: u64) -> Result<Response, Trouble> {
        let mut request = self.client.request(Method::GET, url)?;
        if from > 0 {
            request = request.header(RANGE, format!("bytes={from}-"));
        }
        Ok(self.unless_stopped(client::try_send(request)).await??)
    }

    /// Opens a partial download and hashes what it holds. One that can't be the start of the file is
    /// emptied.
    async fn open_part(
        self: &Arc<Self>,
        path: PathBuf,
        item: &Arc<DownloadItem>,
    ) -> Result<Sink, Error> {
        let engine = Arc::clone(self);
        let item = Arc::clone(item);
        blocking(move || {
            let mut sink = Sink::part(path, item.hash)?;
            if let Place::Part { file, path } = &mut sink.place {
                engine.read_through(file, path, &mut sink.checker)?;
            }
            let had = Some(sink.checker.len());
            let is_a_start = had < item.size || sink.checker.is_right(item.size);
            if is_a_start { Ok(sink) } else { sink.restart() }
        })
        .await?
    }

    async fn unless_stopped<T>(&self, work: impl Future<Output = T>) -> Result<T, Error> {
        self.stop
            .run_until_cancelled(work)
            .await
            .ok_or_else(cancelled)
    }

    fn check_stop(&self) -> Result<(), Error> {
        if self.stop.is_cancelled() {
            Err(cancelled())
        } else {
            Ok(())
        }
    }
}

/// Where a body goes while it arrives.
struct Sink {
    place: Place,
    checker: Checker,
}

enum Place {
    /// Beside the destination. Deletes itself when it is dropped before it has its name.
    Temp(NamedTempFile),
    /// In the cache folder. Stays, for the next try or the next job.
    Part { file: File, path: PathBuf },
}

impl Sink {
    fn temp(item: &DownloadItem) -> Result<Self, Error> {
        let folder = make_folder_of(&item.dest)?;
        let temp = NamedTempFile::new_in(folder).map_err(|err| Error::io(folder, err))?;
        Ok(Self {
            place: Place::Temp(temp),
            checker: Checker::new(item.hash),
        })
    }

    /// Opens the partial download at its start.
    fn part(path: PathBuf, hash: Option<Hash>) -> Result<Self, Error> {
        make_folder_of(&path)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|err| Error::io(&path, err))?;
        Ok(Self {
            place: Place::Part { file, path },
            checker: Checker::new(hash),
        })
    }

    fn write(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let (file, path) = match &mut self.place {
            Place::Temp(temp) => {
                let path = temp.path().to_owned();
                (temp.as_file_mut(), path)
            }
            Place::Part { file, path } => (file, path.clone()),
        };
        file.write_all(bytes).map_err(|err| Error::io(path, err))?;
        self.checker.update(bytes);
        Ok(())
    }

    /// Empties a partial download.
    fn restart(mut self) -> Result<Self, Error> {
        if let Place::Part { file, path } = &mut self.place {
            file.set_len(0)
                .and_then(|()| file.rewind())
                .map_err(|err| Error::io(path, err))?;
        }
        self.checker = self.checker.fresh();
        Ok(self)
    }

    /// Gives the file its name, replacing what is there. Its folder is made if it's missing.
    fn move_to(self, dest: &Path) -> Result<(), Error> {
        let folder = make_folder_of(dest)?;
        match self.place {
            Place::Temp(temp) => persist(temp, dest),
            Place::Part { file, path } => {
                drop(file);
                match fs::rename(&path, dest) {
                    Ok(()) => Ok(()),
                    // The cache can be on another disk: Linux keeps it in its own folder.
                    Err(err) if err.kind() == io::ErrorKind::CrossesDevices => {
                        persist(copy_beside(&path, folder)?, dest)?;
                        delete_part(&path);
                        Ok(())
                    }
                    Err(_) => rename_retry(&path, dest),
                }
            }
        }
    }
}

fn persist(temp: NamedTempFile, dest: &Path) -> Result<(), Error> {
    match temp.into_temp_path().persist(dest) {
        Ok(()) => Ok(()),
        // Waits for a scanner or the game to let go of the old file.
        Err(held) => rename_retry(&held.path, dest),
    }
}

pub(super) fn copy_beside(from: &Path, folder: &Path) -> Result<NamedTempFile, Error> {
    let mut temp = NamedTempFile::new_in(folder).map_err(|err| Error::io(folder, err))?;
    File::open(from)
        .and_then(|mut from| io::copy(&mut from, temp.as_file_mut()))
        .map_err(|err| Error::io(temp.path(), err))?;
    Ok(temp)
}

/// Writes the last bytes, checks the file and gives it its name. One trip to a blocking thread,
/// which for a small file is the only one.
async fn finish(
    sink: Option<Sink>,
    batch: Vec<u8>,
    item: Arc<DownloadItem>,
    url: Url,
) -> Result<Metadata, Trouble> {
    blocking(move || {
        let mut sink = sink.map_or_else(|| Sink::temp(&item), Ok)?;
        sink.write(&batch)?;
        if !sink.checker.is_right(item.size) {
            let got = format!("got {} bytes that don't match", sink.checker.len());
            return Err(Trouble::Damaged(damaged(&item, &url, &got)));
        }
        let dest = &item.dest;
        if item.hash.is_none() {
            tracing::info!("{url} has no hash to check, saved to {}", dest.display());
        }
        sink.move_to(dest)?;
        if item.executable {
            make_executable(dest)?;
        }
        Ok(fs::metadata(dest).map_err(|err| Error::io(dest, err))?)
    })
    .await?
}

fn damaged(item: &DownloadItem, url: &Url, what: &str) -> Error {
    let size = item.size.map(|size| format!("{size} bytes"));
    let hash = item.hash.map(|hash| format!("hash {hash}"));
    let wanted: Vec<String> = [size, hash].into_iter().flatten().collect();
    Error::new(
        ErrorKind::Corrupted,
        format!("{url}: {what}; expected {}", wanted.join(", ")),
    )
}

/// The right to write one partial download, held for as long as its file downloads.
struct PartClaim(PathBuf);

static CLAIMED_PARTS: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

impl PartClaim {
    /// `None` while another download, in this job or another, has it.
    fn take(path: PathBuf) -> Option<Self> {
        let mut claimed = CLAIMED_PARTS.lock().unwrap_or_else(PoisonError::into_inner);
        // Not `then_some`: a claim made and dropped here would wait for this lock forever.
        claimed.insert(path.clone()).then(|| Self(path))
    }
}

impl Drop for PartClaim {
    fn drop(&mut self) {
        let mut claimed = CLAIMED_PARTS.lock().unwrap_or_else(PoisonError::into_inner);
        claimed.remove(&self.0);
    }
}

async fn discard(part: Option<&PartClaim>) {
    if let Some(PartClaim(path)) = part {
        let path = path.clone();
        // It can only fail by panicking, and then the next try checks what the file holds.
        let _ = blocking(move || delete_part(&path)).await;
    }
}

/// A partial download that can't be deleted does no harm: whoever opens it next checks it first.
fn delete_part(path: &Path) {
    if let Err(err) = remove_retry(path) {
        tracing::info!(error = &err as &dyn StdError, "a partial download stays");
    }
}

/// One file's share of the job's progress, taken back when a try starts over.
struct Tally<'a> {
    progress: &'a watch::Sender<Progress>,
    /// Bytes of the file so far.
    done: u64,
    expected: u64,
    /// Bytes over the network, in every try.
    received: u64,
}

impl<'a> Tally<'a> {
    fn new(progress: &'a watch::Sender<Progress>, size: Option<u64>) -> Self {
        Self {
            progress,
            done: 0,
            expected: size.unwrap_or(0),
            received: 0,
        }
    }

    fn start_from(&mut self, done: u64) {
        let before = std::mem::replace(&mut self.done, done);
        self.progress
            .send_modify(|progress| replace(&mut progress.bytes_done, before, done));
    }

    fn add(&mut self, bytes: u64) {
        self.received += bytes;
        self.start_from(self.done + bytes);
    }

    /// The server named a size the caller didn't know.
    fn expect(&mut self, size: u64) {
        let before = std::mem::replace(&mut self.expected, size);
        self.progress
            .send_modify(|progress| replace(&mut progress.bytes_total, before, size));
    }
}

/// Swaps one part of a sum. Saturating, because another stage may have started the sum again.
fn replace(sum: &mut u64, before: u64, now: u64) {
    *sum = (*sum + now).saturating_sub(before);
}

struct Outcome {
    report: DownloadReport,
    /// Files that needed no download.
    from_cache: u64,
    failure: Option<Error>,
}

impl Outcome {
    fn add(
        &mut self,
        done: Result<Result<Downloaded, Error>, JoinError>,
        index: &mut VerifyIndex,
        stop: &CancellationToken,
    ) {
        match done.map_err(stopped_unexpectedly).flatten() {
            Ok(file) => {
                if file.is_from_cache {
                    self.from_cache += 1;
                } else {
                    self.report.files_downloaded += 1;
                }
                self.report.bytes_downloaded += file.bytes;
                if let Some(hash) = file.item.hash {
                    index.record(&file.item.dest, &file.metadata, hash);
                }
            }
            Err(err) => {
                stop.cancel();
                // The files a failure stops can end before the one that failed.
                let is_first = self
                    .failure
                    .as_ref()
                    .is_none_or(|first| first.kind() == ErrorKind::Cancelled);
                if is_first {
                    self.failure = Some(err);
                }
            }
        }
    }
}

/// Makes every destination absolute and keeps one item for each.
fn one_per_file(items: Vec<DownloadItem>) -> Result<Vec<DownloadItem>, Error> {
    let mut unique: Vec<DownloadItem> = Vec::with_capacity(items.len());
    let mut seen: HashMap<PathBuf, usize> = HashMap::with_capacity(items.len());
    for mut item in items {
        item.dest = std::path::absolute(&item.dest).map_err(|err| Error::io(&item.dest, err))?;
        let Some(&first) = seen.get(&item.dest) else {
            seen.insert(item.dest.clone(), unique.len());
            unique.push(item);
            continue;
        };
        match (unique[first].hash, item.hash) {
            (Some(first), Some(second)) if first != second => {
                let dest = item.dest.display();
                return Err(Error::new(
                    ErrorKind::Other,
                    format!("{dest} was asked for with two hashes, {first} and {second}"),
                ));
            }
            (None, Some(_)) => unique[first] = item,
            _ => {}
        }
    }
    Ok(unique)
}

fn known_bytes(items: &[DownloadItem]) -> u64 {
    items.iter().filter_map(|item| item.size).sum()
}

/// The folder is cache: one that can't be read or cleaned is no reason to fail.
fn delete_old_parts(folder: &Path) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let age = entry
            .metadata()
            .and_then(|metadata| metadata.modified())
            .ok()
            .and_then(|modified| SystemTime::now().duration_since(modified).ok());
        if age.is_some_and(|age| age > PART_LIFETIME) {
            delete_part(&entry.path());
        }
    }
}

pub(super) fn make_folder_of(path: &Path) -> Result<&Path, Error> {
    let folder = path.parent().unwrap_or(path);
    fs::create_dir_all(folder).map_err(|err| Error::io(folder, err))?;
    Ok(folder)
}

#[cfg(unix)]
fn make_executable(path: &Path) -> Result<(), Error> {
    use std::os::unix::fs::PermissionsExt;

    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).map_err(|err| Error::io(path, err))
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> Result<(), Error> {
    Ok(())
}

/// Runs file work off the async workers. It always runs to its end, so callers wait for it even
/// when the job is cancelled.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Error> {
    let work = tokio::task::spawn_blocking(work);
    work.await.map_err(stopped_unexpectedly)
}

fn stopped_unexpectedly(err: JoinError) -> Error {
    Error::new(ErrorKind::Other, "a download stopped unexpectedly").with_source(err)
}

fn cancelled() -> Error {
    Error::new(ErrorKind::Cancelled, "the job was cancelled")
}

#[cfg(test)]
mod tests;
