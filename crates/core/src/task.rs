//! Jobs: every slow operation runs as one, reports how far it is, and can be cancelled.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use tokio::runtime::Handle;
use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use tracing::Instrument;

use crate::error::{Error, ErrorKind};

const EVENT_CAPACITY: usize = 256;

/// Unique while the launcher runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct JobId(pub u64);

/// What a job is doing now. The app and the dev CLI give each one words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Stage {
    #[default]
    Preparing,
    Verifying,
    Downloading,
    DownloadingGame,
    DownloadingJava,
    /// Holds the loader's display name.
    InstallingLoader(&'static str),
    /// The loader is there, but something its setup made is missing or changed, so that runs again.
    PreparingLoader(&'static str),
    Starting,
}

/// How far a job is. The numbers belong to the stage: they start again when it changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Progress {
    pub stage: Stage,
    pub files_done: u64,
    pub files_total: u64,
    pub bytes_done: u64,
    /// Counts only what is known so far: it grows when a server names a file's size.
    pub bytes_total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobEvent {
    Warning(String),
    Log(String),
    Finished,
    /// `message` is what the player reads, `Error::sentence()`. The details are in the error that
    /// [`JobHandle::wait`] returns.
    Failed {
        kind: ErrorKind,
        message: String,
    },
}

/// What the work inside a job gets.
#[derive(Debug, Clone)]
pub struct JobContext {
    /// Changed with `send_modify`; readers poll it.
    pub progress: watch::Sender<Progress>,
    /// Warnings and log lines go through [`JobContext::warn`] and [`JobContext::log`], which never
    /// wait. [`spawn_job`] sends `Finished` and `Failed`.
    pub events: mpsc::Sender<JobEvent>,
    pub cancel: CancellationToken,
    dropped: Arc<AtomicU64>,
}

impl JobContext {
    /// Dropped and counted when nobody has read the last 256 events.
    pub fn warn(&self, text: impl Into<String>) {
        self.offer(JobEvent::Warning(text.into()));
    }

    /// Dropped and counted when nobody has read the last 256 events.
    pub fn log(&self, text: impl Into<String>) {
        self.offer(JobEvent::Log(text.into()));
    }

    fn offer(&self, event: JobEvent) {
        if let Err(TrySendError::Full(_)) = self.events.try_send(event) {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Starts a stage with its totals and nothing done.
    pub fn start_stage(&self, stage: Stage, files_total: u64, bytes_total: u64) {
        self.progress.send_replace(Progress {
            stage,
            files_total,
            bytes_total,
            ..Progress::default()
        });
    }
}

/// The caller's side of a job. Dropping it doesn't stop the job; `cancel` does.
#[derive(Debug)]
#[must_use]
pub struct JobHandle<T> {
    pub id: JobId,
    pub progress: watch::Receiver<Progress>,
    /// Whoever holds this drains it: a job can't end while 256 events wait here unread. It closes
    /// after `Finished` or `Failed`.
    pub events: mpsc::Receiver<JobEvent>,
    pub cancel: CancellationToken,
    result: JoinHandle<Result<T, Error>>,
}

impl<T> JobHandle<T> {
    /// The job's result. Events nobody has read yet are thrown away.
    pub async fn wait(mut self) -> Result<T, Error> {
        self.events.close();
        self.result.await.unwrap_or_else(|err| Err(stopped(err)))
    }
}

/// Starts `work` on `handle`'s runtime. A panic inside it is an `Other` error like any other
/// failure, and the launcher stays up.
pub fn spawn_job<T, W, F>(handle: &Handle, work: W) -> JobHandle<T>
where
    T: Send + 'static,
    W: FnOnce(JobContext) -> F + Send + 'static,
    F: Future<Output = Result<T, Error>> + Send + 'static,
{
    static NEXT_ID: AtomicU64 = AtomicU64::new(1);
    let id = JobId(NEXT_ID.fetch_add(1, Ordering::Relaxed));
    let (progress, progress_reader) = watch::channel(Progress::default());
    let (events, event_reader) = mpsc::channel(EVENT_CAPACITY);
    let cancel = CancellationToken::new();
    let dropped = Arc::new(AtomicU64::new(0));
    let context = JobContext {
        progress,
        events: events.clone(),
        cancel: cancel.clone(),
        dropped: Arc::clone(&dropped),
    };

    let span = tracing::info_span!("job", id = id.0);
    // Its own task, so that its panic ends there.
    let work = handle.spawn(async move { work(context).await }.instrument(span.clone()));
    let supervisor = async move {
        let result = work.await.unwrap_or_else(|err| Err(stopped(err)));
        let dropped = dropped.load(Ordering::Relaxed);
        if dropped > 0 {
            tracing::warn!("{dropped} warnings and log lines were dropped: nobody read them");
        }
        let last = match &result {
            Ok(_) => JobEvent::Finished,
            Err(err) => JobEvent::Failed {
                kind: err.kind(),
                message: err.sentence().to_owned(),
            },
        };
        // Refused only when the reader is gone.
        let _ = events.send(last).await;
        result
    };
    JobHandle {
        id,
        progress: progress_reader,
        events: event_reader,
        cancel,
        result: handle.spawn(supervisor.instrument(span)),
    }
}

fn stopped(err: tokio::task::JoinError) -> Error {
    Error::new(ErrorKind::Other, "the job stopped unexpectedly").with_source(err)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn start<T, F>(work: impl FnOnce(JobContext) -> F + Send + 'static) -> JobHandle<T>
    where
        T: Send + 'static,
        F: Future<Output = Result<T, Error>> + Send + 'static,
    {
        spawn_job(&Handle::current(), work)
    }

    async fn all_events<T>(job: &mut JobHandle<T>) -> Vec<JobEvent> {
        let mut events = Vec::new();
        while let Some(event) = job.events.recv().await {
            events.push(event);
        }
        events
    }

    #[tokio::test]
    async fn a_job_reports_its_progress_its_events_and_its_result() {
        let mut job = start(|ctx| async move {
            ctx.start_stage(Stage::DownloadingJava, 3, 900);
            ctx.log("one");
            ctx.warn("two");
            ctx.progress.send_modify(|progress| progress.files_done = 2);
            Ok(7)
        });
        assert_eq!(
            all_events(&mut job).await,
            [
                JobEvent::Log("one".to_owned()),
                JobEvent::Warning("two".to_owned()),
                JobEvent::Finished,
            ]
        );
        assert_eq!(
            *job.progress.borrow(),
            Progress {
                stage: Stage::DownloadingJava,
                files_done: 2,
                files_total: 3,
                bytes_done: 0,
                bytes_total: 900,
            }
        );
        assert_eq!(job.wait().await.unwrap(), 7);
    }

    #[tokio::test]
    async fn a_slow_reader_loses_warnings_but_never_the_end() {
        // One thread runs this test and the job, so the job sends all 300 before anyone reads: the
        // channel holds 256.
        let mut job = start(|ctx| async move {
            for number in 0..300 {
                ctx.warn(format!("warning {number}"));
            }
            Ok(ctx.dropped.load(Ordering::Relaxed))
        });
        let events = all_events(&mut job).await;
        assert_eq!(events.len(), 257);
        assert_eq!(events[255], JobEvent::Warning("warning 255".to_owned()));
        assert_eq!(events[256], JobEvent::Finished);
        assert_eq!(job.wait().await.unwrap(), 44);
    }

    #[tokio::test]
    async fn a_job_nobody_listens_to_runs_to_the_end() {
        let mut job = start(|ctx| async move {
            tokio::task::yield_now().await;
            for number in 0..300 {
                ctx.log(format!("line {number}"));
            }
            Ok("done")
        });
        job.events.close();
        assert_eq!(job.wait().await.unwrap(), "done");
    }

    #[tokio::test]
    async fn waiting_with_a_full_channel_still_ends() {
        let job = start(|ctx| async move {
            for number in 0..300 {
                ctx.log(format!("line {number}"));
            }
            Ok(())
        });
        tokio::task::yield_now().await;
        let waited = tokio::time::timeout(Duration::from_secs(5), job.wait()).await;
        waited.unwrap().unwrap();
    }

    #[tokio::test]
    async fn a_panic_ends_the_job_and_nothing_else() {
        let mut job = start(|_| async move {
            let empty: [u8; 0] = [];
            Ok(empty[std::hint::black_box(0)])
        });
        assert_eq!(
            all_events(&mut job).await,
            [JobEvent::Failed {
                kind: ErrorKind::Other,
                message: "Something went wrong. Copy the details below when you report it."
                    .to_owned(),
            }]
        );
        let err = job.wait().await.unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Other);
        assert_eq!(err.to_string(), "the job stopped unexpectedly");
    }

    #[tokio::test]
    async fn a_failure_says_what_the_player_reads_and_wait_has_the_details() {
        let mut job = start(|_| async move {
            Err::<(), _>(Error::new(ErrorKind::Invalid, "Pick a name first."))
        });
        assert_eq!(
            all_events(&mut job).await,
            [JobEvent::Failed {
                kind: ErrorKind::Invalid,
                message: "Pick a name first.".to_owned(),
            }]
        );
        assert_eq!(job.wait().await.unwrap_err().kind(), ErrorKind::Invalid);
    }

    #[tokio::test]
    async fn cancel_reaches_the_work() {
        let first = start(|ctx| async move {
            ctx.cancel.cancelled().await;
            Ok(ctx.cancel.is_cancelled())
        });
        let second = start(|ctx| async move { Ok(ctx.cancel.is_cancelled()) });
        assert_ne!(first.id, second.id);
        first.cancel.cancel();
        assert!(first.wait().await.unwrap());
        assert!(!second.wait().await.unwrap());
    }
}
