use std::fmt::Write as _;

use prism_rust_core::build_info::{BuildInfo, user_agent};
use prism_rust_core::endpoints::Endpoints;
use prism_rust_core::lock::DataLock;
use prism_rust_core::meta::manifest::{VersionManifest, VersionSupport, VersionType};
use prism_rust_core::net::client::{Client, ClientOptions};
use prism_rust_core::platform::{Platform, os_version};

use super::Context;

/// List Mojang's versions, newest first, and whether this build can play them
#[derive(clap::Args)]
pub struct Args {
    /// List every version: snapshots and the ones that will never play too
    #[arg(long)]
    all: bool,
}

pub async fn run(args: Args, context: &Context) -> anyhow::Result<()> {
    let platform = Platform::current()?;
    // On stderr, so that stdout is the same on every computer.
    eprintln!("Prism Rust on {platform}, version {}", os_version());

    let _lock = DataLock::acquire(&context.paths)?;
    let client = Client::new(
        Endpoints::live()?,
        &user_agent(BuildInfo::current().ua_contact),
        ClientOptions::default(),
    )?;
    let manifest = VersionManifest::load(&client, &context.paths).await?;

    let mut lines = String::new();
    for version in &manifest.versions {
        let support = version.support();
        let listed = version.kind == VersionType::Release && support != VersionSupport::Never;
        if args.all || listed {
            writeln!(
                lines,
                "{}  {}  {}",
                version.id,
                version.kind,
                label(support)
            )?;
        }
    }
    print!("{lines}");
    Ok(())
}

fn label(support: VersionSupport) -> &'static str {
    match support {
        VersionSupport::Playable => "playable",
        VersionSupport::Later => "later",
        VersionSupport::Never => "not supported",
    }
}
