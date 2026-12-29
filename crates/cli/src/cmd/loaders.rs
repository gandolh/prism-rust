use std::fmt::Write as _;

use clap::builder::{PossibleValuesParser, TypedValueParser};
use prism_rust_core::build_info::{BuildInfo, user_agent};
use prism_rust_core::endpoints::Endpoints;
use prism_rust_core::error::Error;
use prism_rust_core::install::InstallOptions;
use prism_rust_core::loader::forge::installed;
use prism_rust_core::loader::{
    LoaderKind, LoaderVersion, default_version, install, no_version, versions,
};
use prism_rust_core::lock::DataLock;
use prism_rust_core::net::client::{Client, ClientOptions};
use prism_rust_core::net::download::Verify;
use prism_rust_core::settings::Settings;
use prism_rust_core::task::spawn_job;
use tokio::runtime::Handle;

use super::Context;
use super::launch::follow;
use crate::messages;

/// The loaders that `loaders install` puts in the data folder by themselves.
const WITH_INSTALLER: &[LoaderKind] = &[LoaderKind::Forge, LoaderKind::NeoForge];

/// List a mod loader's versions for a version of the game, newest first
#[derive(clap::Args)]
#[command(args_conflicts_with_subcommands = true, subcommand_negates_reqs = true)]
pub struct Args {
    #[command(subcommand)]
    action: Option<Action>,
    #[arg(required = true, value_parser = one_of(&LoaderKind::ALL))]
    loader: Option<LoaderKind>,
    /// A version id, as `versions` lists it
    #[arg(required = true, value_name = "GAME VERSION")]
    game: Option<String>,
}

#[derive(clap::Subcommand)]
enum Action {
    /// Put Forge or NeoForge in the data folder, with the game and the Java it is for. Makes no
    /// installation and starts nothing
    Install {
        #[arg(value_parser = one_of(WITH_INSTALLER))]
        loader: LoaderKind,
        /// A version id, as `versions` lists it
        #[arg(value_name = "GAME VERSION")]
        game: String,
        /// One that `loaders` lists, in place of the recommended one
        #[arg(long, value_name = "VERSION")]
        version: Option<String>,
    },
}

/// Takes the names of these loaders in small letters.
pub fn one_of(kinds: &'static [LoaderKind]) -> impl TypedValueParser<Value = LoaderKind> {
    let name = |kind: &LoaderKind| match kind {
        LoaderKind::Fabric => "fabric",
        LoaderKind::Quilt => "quilt",
        LoaderKind::Forge => "forge",
        LoaderKind::NeoForge => "neoforge",
    };
    PossibleValuesParser::new(kinds.iter().map(name)).try_map(move |given| {
        let named = kinds.iter().find(|kind| name(kind) == given);
        named.copied().ok_or("isn't a loader")
    })
}

pub async fn run(args: Args, context: &Context) -> anyhow::Result<()> {
    let _lock = DataLock::acquire(&context.paths)?;
    match args {
        Args {
            action:
                Some(Action::Install {
                    loader,
                    game,
                    version,
                }),
            ..
        } => install_one(loader, game, version, context).await,
        Args {
            loader: Some(loader),
            game: Some(game),
            ..
        } => print_list(loader, &game, context).await,
        _ => anyhow::bail!("a loader and a version of the game are needed"),
    }
}

async fn print_list(kind: LoaderKind, game: &str, context: &Context) -> anyhow::Result<()> {
    let listed = list(kind, game, context).await?;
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

async fn install_one(
    kind: LoaderKind,
    game: String,
    version: Option<String>,
    context: &Context,
) -> anyhow::Result<()> {
    let version = match version {
        Some(version) => version,
        None => recommended(kind, &game, context).await?,
    };
    let loaded = Settings::load(&context.paths)?;
    if let Some(warning) = loaded.warning {
        eprintln!("{}", messages::settings_warning(warning));
    }
    let options = InstallOptions {
        concurrency: loaded.settings.concurrent_downloads,
        verify: Verify::Quick,
    };
    let (client, paths) = (client()?, context.paths.clone());
    let (own_version, own_game) = (version.clone(), game.clone());
    let mut job = spawn_job(&Handle::current(), move |ctx| async move {
        install(
            kind,
            &own_version,
            &own_game,
            &client,
            &paths,
            &options,
            &ctx,
        )
        .await
    });
    follow(&mut job).await;
    job.wait().await?;
    let installed = installed(kind, &version, &game, &context.paths).await?;
    print!(
        "{}",
        messages::loader_installed(kind, &version, &game, &installed)
    );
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
    let listed = versions(kind, game, &client()?, &context.paths).await?;
    if listed.is_empty() {
        return Err(no_version(kind, game));
    }
    Ok(listed)
}

fn client() -> Result<Client, Error> {
    Client::new(
        Endpoints::live()?,
        &user_agent(BuildInfo::current().ua_contact),
        ClientOptions::default(),
    )
}
