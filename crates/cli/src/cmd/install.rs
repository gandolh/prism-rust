use std::time::Duration;

use prism_rust_core::build_info::{BuildInfo, user_agent};
use prism_rust_core::endpoints::Endpoints;
use prism_rust_core::install::{InstallOptions, install};
use prism_rust_core::lock::DataLock;
use prism_rust_core::meta::rules::{Features, RuleContext};
use prism_rust_core::meta::version::Version;
use prism_rust_core::net::client::{Client, ClientOptions};
use prism_rust_core::net::download::Verify;
use prism_rust_core::platform::{Platform, os_version};
use prism_rust_core::settings::Settings;
use prism_rust_core::task::{JobEvent, JobHandle, Progress, Stage, spawn_job};
use tokio::runtime::Handle;
use tokio::time::{Instant, interval_at};

use super::Context;
use crate::messages;

/// Download a version's game files, everything it needs but Java
#[derive(clap::Args)]
pub struct Args {
    /// A version id, as `versions` lists it
    version: String,
    /// Check every file again and download the damaged ones
    #[arg(long)]
    repair: bool,
}

pub async fn run(args: Args, context: &Context) -> anyhow::Result<()> {
    let rule_ctx = RuleContext {
        platform: Platform::current()?,
        os_version: os_version(),
        features: Features::default(),
    };
    // First: loading the version already writes the data folder.
    let _lock = DataLock::acquire(&context.paths)?;
    let loaded = Settings::load(&context.paths)?;
    if let Some(warning) = loaded.warning {
        eprintln!("{}", messages::settings_warning(warning));
    }
    let client = Client::new(
        Endpoints::live()?,
        &user_agent(BuildInfo::current().ua_contact),
        ClientOptions::default(),
    )?;
    let version = Version::load(&args.version, &client, &context.paths).await?;

    let options = InstallOptions {
        concurrency: loaded.settings.concurrent_downloads,
        verify: if args.repair {
            Verify::Full
        } else {
            Verify::Quick
        },
    };
    let paths = context.paths.clone();
    let id = version.id.clone();
    let mut job = spawn_job(&Handle::current(), move |ctx| async move {
        install(&version, &rule_ctx, &paths, &client, &options, &ctx).await
    });
    follow(&mut job).await;
    let report = job.wait().await?;
    println!(
        "Minecraft {id} is installed ({} files checked, {} MB downloaded).",
        grouped(report.files_checked),
        grouped(megabytes(report.bytes_downloaded))
    );
    Ok(())
}

/// Prints the job's events as they come, and how far the download is once a second, until it ends.
async fn follow<T>(job: &mut JobHandle<T>) {
    let second = Duration::from_secs(1);
    let mut seconds = interval_at(Instant::now() + second, second);
    loop {
        tokio::select! {
            event = job.events.recv() => match event {
                Some(JobEvent::Warning(text) | JobEvent::Log(text)) => eprintln!("{text}"),
                Some(JobEvent::Finished | JobEvent::Failed { .. }) | None => return,
            },
            _ = seconds.tick() => {
                let progress = *job.progress.borrow();
                if progress.stage == Stage::DownloadingGame {
                    eprintln!("{}", downloading(progress));
                }
            }
        }
    }
}

fn downloading(progress: Progress) -> String {
    format!(
        "Downloading game files: {} / {} files, {} / {} MB",
        grouped(progress.files_done),
        grouped(progress.files_total),
        grouped(megabytes(progress.bytes_done)),
        grouped(megabytes(progress.bytes_total))
    )
}

fn megabytes(bytes: u64) -> u64 {
    (bytes + 500_000) / 1_000_000
}

/// `3912` as `3,912`.
fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::with_capacity(digits.len() * 4 / 3);
    for (position, digit) in digits.chars().enumerate() {
        if position > 0 && (digits.len() - position).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_progress_line_groups_thousands_and_rounds_to_megabytes() {
        let progress = Progress {
            stage: Stage::DownloadingGame,
            files_done: 1234,
            files_total: 3912,
            bytes_done: 119_500_000,
            bytes_total: 1_485_499_999,
        };
        assert_eq!(
            downloading(progress),
            "Downloading game files: 1,234 / 3,912 files, 120 / 1,485 MB"
        );
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1_000_000), "1,000,000");
    }
}
