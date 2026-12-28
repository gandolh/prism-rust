use std::fmt::Write as _;

use prism_rust_core::build_info::{BuildInfo, user_agent};
use prism_rust_core::endpoints::Endpoints;
use prism_rust_core::error::Error;
use prism_rust_core::loader::{LoaderKind, LoaderVersion, default_version, no_version, versions};
use prism_rust_core::lock::DataLock;
use prism_rust_core::net::client::{Client, ClientOptions};

use super::Context;

/// List a mod loader's versions for a version of the game, newest first
#[derive(clap::Args)]
pub struct Args {
    loader: Loader,
    /// A version id, as `versions` lists it
    #[arg(value_name = "GAME VERSION")]
    game: String,
}

/// The loaders this build installs.
#[derive(Debug, Clone, Copy, clap::ValueEnum)]
pub enum Loader {
    Fabric,
    Quilt,
}

impl From<Loader> for LoaderKind {
    fn from(loader: Loader) -> Self {
        match loader {
            Loader::Fabric => Self::Fabric,
            Loader::Quilt => Self::Quilt,
        }
    }
}

pub async fn run(args: Args, context: &Context) -> anyhow::Result<()> {
    let _lock = DataLock::acquire(&context.paths)?;
    let listed = list(args.loader.into(), &args.game, context).await?;
    let recommended = default_version(&listed);
    let mut lines = String::new();
    for version in &listed {
        let note = if Some(version) == recommended {
            "  recommended"
        } else if version.is_beta() {
            "  beta"
        } else {
            ""
        };
        writeln!(lines, "{}{note}", version.version)?;
    }
    print!("{lines}");
    Ok(())
}

/// The version to take when nobody names one.
pub async fn recommended(
    kind: LoaderKind,
    game: &str,
    context: &Context,
) -> anyhow::Result<String> {
    let listed = list(kind, game, context).await?;
    let version = default_version(&listed).ok_or_else(|| no_version(kind, game))?;
    Ok(version.version.clone())
}

/// Never empty.
async fn list(
    kind: LoaderKind,
    game: &str,
    context: &Context,
) -> Result<Vec<LoaderVersion>, Error> {
    let client = Client::new(
        Endpoints::live()?,
        &user_agent(BuildInfo::current().ua_contact),
        ClientOptions::default(),
    )?;
    let listed = versions(kind, game, &client, &context.paths).await?;
    if listed.is_empty() {
        return Err(no_version(kind, game));
    }
    Ok(listed)
}
