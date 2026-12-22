use prism_rust_core::build_info::{BuildInfo, user_agent};
use prism_rust_core::endpoints::Endpoints;
use prism_rust_core::java::{ensure, repair};
use prism_rust_core::lock::DataLock;
use prism_rust_core::meta::version::Version;
use prism_rust_core::net::client::{Client, ClientOptions};
use prism_rust_core::platform::Platform;
use prism_rust_core::task::{JobEvent, spawn_job};
use tokio::runtime::Handle;

use super::Context;

/// Download the Java a version needs, and say where it is
#[derive(clap::Args)]
pub struct Args {
    /// A version id, as `versions` lists it
    version: String,
    /// Check every file of the installed Java again and download the damaged ones
    #[arg(long)]
    repair: bool,
}

pub async fn run(args: Args, context: &Context) -> anyhow::Result<()> {
    let host = Platform::current()?;
    // First: loading the version already writes the data folder.
    let _lock = DataLock::acquire(&context.paths)?;
    let client = Client::new(
        Endpoints::live()?,
        &user_agent(BuildInfo::current().ua_contact),
        ClientOptions::default(),
    )?;
    let version = Version::load(&args.version, &client, &context.paths).await?;

    let paths = context.paths.clone();
    let mut job = spawn_job(&Handle::current(), move |ctx| async move {
        if args.repair {
            repair(&version, host, &paths, &client, &ctx).await
        } else {
            ensure(&version, host, &paths, &client, &ctx).await
        }
    });
    while let Some(event) = job.events.recv().await {
        if let JobEvent::Warning(text) | JobEvent::Log(text) = event {
            eprintln!("{text}");
        }
    }
    let runtime = job.wait().await?;
    println!(
        "Java {} ({}, {}) is at {}",
        runtime.choice.version_name,
        runtime.choice.component,
        runtime.choice.platform_key,
        runtime.java.display()
    );
    Ok(())
}
