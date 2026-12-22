use std::path::PathBuf;
use std::time::Duration;

use anyhow::Context as _;
use prism_rust_core::build_info::{BuildInfo, user_agent};
use prism_rust_core::endpoints::Endpoints;
use prism_rust_core::lock::DataLock;
use prism_rust_core::net::Url;
use prism_rust_core::net::client::{Client, ClientOptions};
use prism_rust_core::net::download::{DownloadItem, DownloadOptions, Hash, download};
use prism_rust_core::settings::Settings;
use prism_rust_core::task::{JobEvent, JobHandle, spawn_job};
use tokio::runtime::Handle;
use tokio::time::{Instant, interval_at};

use super::Context;
use crate::messages;

/// Download one file and check it, to try the download engine on a real server
#[derive(clap::Args)]
pub struct Args {
    url: Url,
    /// The file's SHA-1, 40 hex digits
    #[arg(value_parser = sha1)]
    sha1: Hash,
    /// Save to this file, not to the current folder under the URL's file name
    #[arg(long, value_name = "PATH")]
    to: Option<PathBuf>,
}

pub async fn run(args: Args, context: &Context) -> anyhow::Result<()> {
    let dest = match args.to {
        Some(path) => path,
        None => file_name(&args.url)
            .context("the URL names no file: say where to save it with --to")?
            .into(),
    };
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
    let options = DownloadOptions::new(&context.paths, loaded.settings.concurrent_downloads);
    let items = vec![DownloadItem::new(vec![args.url], &dest).hash(args.sha1)];
    let mut job = spawn_job(&Handle::current(), |ctx| async move {
        download(&client, items, &options, &ctx).await
    });
    follow(&mut job).await;
    let report = job.wait().await?;
    println!(
        "Downloaded {} ({} MB)",
        dest.display(),
        megabytes(report.bytes_downloaded)
    );
    Ok(())
}

/// Prints the job's events as they come, and how far it is once a second, until it ends.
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
                eprintln!(
                    "{} / {} MB",
                    megabytes(progress.bytes_done),
                    megabytes(progress.bytes_total)
                );
            }
        }
    }
}

fn file_name(url: &Url) -> Option<&str> {
    url.path_segments()?
        .next_back()
        .filter(|name| !name.is_empty())
}

fn megabytes(bytes: u64) -> u64 {
    (bytes + 500_000) / 1_000_000
}

fn sha1(text: &str) -> Result<Hash, &'static str> {
    Hash::from_hex(text)
        .filter(|hash| matches!(hash, Hash::Sha1(_)))
        .ok_or("a SHA-1 has 40 hex digits")
}
