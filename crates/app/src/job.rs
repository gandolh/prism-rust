//! Reads a running job for the window.

use std::time::Duration;

use prism_rust_core::error::Error;
use prism_rust_core::task::{JobEvent, JobHandle, Progress};
use tokio::time::{Instant, sleep_until};

/// The window hears of a job's progress at most 15 times a second.
const LOOK: Duration = Duration::from_millis(67);

/// Reads the job to its end. `show` gets the newest progress when there is a new one, and `warn` every
/// warning, which goes to the launcher's log too, as log lines do. Nothing wakes up while the job is
/// quiet.
pub async fn follow<T>(
    mut job: JobHandle<T>,
    mut show: impl FnMut(Progress),
    mut warn: impl FnMut(String),
) -> Result<T, Error> {
    let mut next_look = Instant::now();
    loop {
        let progress = &mut job.progress;
        let changed = async {
            sleep_until(next_look).await;
            progress
                .changed()
                .await
                .map(|()| *progress.borrow_and_update())
        };
        tokio::select! {
            event = job.events.recv() => match event {
                Some(JobEvent::Warning(text)) => {
                    tracing::warn!("{text}");
                    warn(text);
                }
                Some(JobEvent::Log(text)) => tracing::info!("{text}"),
                // What failed, with its causes, comes from `wait`.
                Some(JobEvent::Finished | JobEvent::Failed { .. }) | None => break,
            },
            Ok(progress) = changed => {
                show(progress);
                next_look = Instant::now() + LOOK;
            }
        }
    }
    job.wait().await
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use prism_rust_core::error::ErrorKind;
    use prism_rust_core::task::{Stage, spawn_job};
    use tokio::runtime::Handle;
    use tokio::time::sleep;

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn two_hundred_updates_a_second_are_shown_at_most_fifteen_times() {
        let job = spawn_job(&Handle::current(), |ctx| async move {
            ctx.start_stage(Stage::DownloadingGame, 600, 0);
            for _ in 0..600 {
                sleep(Duration::from_millis(5)).await;
                ctx.progress
                    .send_modify(|progress| progress.files_done += 1);
            }
            Ok(())
        });
        let start = Instant::now();
        let mut shown = Vec::new();
        follow(
            job,
            |progress| shown.push((start.elapsed(), progress.files_done)),
            |_| {},
        )
        .await
        .unwrap();

        for second in 0..3 {
            let in_it = shown
                .iter()
                .filter(|(at, _)| at.as_secs() == second)
                .count();
            assert!((13..=15).contains(&in_it), "second {second}: {in_it}");
        }
        // 5 ms an update: what is shown is the newest there is, not one from a queue.
        let late = |(at, files): &(Duration, u64)| at.as_millis() as u64 / 5 - files;
        assert!(shown.iter().all(|look| late(look) <= 1), "{shown:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn a_job_with_more_events_than_the_channel_holds_still_ends() {
        let job = spawn_job(&Handle::current(), |ctx| async move {
            for line in 0..1000 {
                ctx.log(format!("line {line}"));
                tokio::task::yield_now().await;
            }
            Err::<(), _>(Error::new(ErrorKind::DiskFull, "writing the client jar"))
        });
        let err = follow(job, |_| {}, |_| {}).await.unwrap_err();
        assert_eq!(err.kind(), ErrorKind::DiskFull);
        assert_eq!(err.to_string(), "writing the client jar");
    }
}
