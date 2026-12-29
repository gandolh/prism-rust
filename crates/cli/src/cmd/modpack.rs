use std::path::PathBuf;
use std::sync::Arc;

use prism_rust_core::build_info::{BuildInfo, user_agent};
use prism_rust_core::endpoints::Endpoints;
use prism_rust_core::installation::InstallationStore;
use prism_rust_core::loader::support;
use prism_rust_core::lock::DataLock;
use prism_rust_core::modplatform::modrinth::{
    Choices, Kind, Modrinth, Pack, PackInstaller, PackPlan, Search, delete_unfinished,
};
use prism_rust_core::net::client::{Client, ClientOptions};
use prism_rust_core::net::download::DownloadOptions;
use prism_rust_core::settings::Settings;
use tokio::runtime::Handle;

use super::launch::follow;
use super::{Context, Told};
use crate::messages;

/// Find modpacks on Modrinth, and make an installation of one
#[derive(clap::Args)]
pub struct Args {
    #[command(subcommand)]
    action: Action,
}

#[derive(clap::Subcommand)]
enum Action {
    /// Find modpacks on Modrinth
    Search {
        /// Empty for the most downloaded ones
        text: String,
    },
    /// Make an installation of a modpack on Modrinth
    Install {
        /// The modpack's name in its address, as `search` prints it
        slug: String,
        /// The id of one of its versions, for another than the newest release
        #[arg(long, value_name = "ID")]
        version: Option<String>,
        #[command(flatten)]
        answers: Answers,
    },
    /// Make an installation of a modpack in an .mrpack file
    Open {
        file: PathBuf,
        #[command(flatten)]
        answers: Answers,
    },
}

#[derive(clap::Args)]
pub(super) struct Answers {
    /// Have this optional file of the modpack too. Can be given more than once
    #[arg(long, value_name = "FILE PATH")]
    pub(super) optional: Vec<String>,
    /// Download from this host, which isn't one of Modrinth's usual ones. Can be given more than once
    #[arg(long, value_name = "HOST")]
    pub(super) allow_host: Vec<String>,
}

pub async fn run(args: Args, context: &Context) -> anyhow::Result<()> {
    let agent = user_agent(BuildInfo::current().ua_contact);
    let client = Client::new(Endpoints::live()?, &agent, ClientOptions::default())?;
    let modrinth = Arc::new(Modrinth::new(client, &context.paths));
    let (answers, wanted) = match args.action {
        Action::Search { text } => return search(&modrinth, text).await,
        Action::Install {
            slug,
            version,
            answers,
        } => (answers, Ok((slug, version))),
        Action::Open { file, answers } => (answers, Err(file)),
    };
    let _lock = DataLock::acquire(&context.paths)?;
    delete_unfinished(&context.paths);
    let loaded = Settings::load(&context.paths)?;
    if let Some(warning) = loaded.warning {
        eprintln!("{}", messages::settings_warning(warning));
    }
    let options = DownloadOptions::new(&context.paths, loaded.settings.concurrent_downloads);
    let store = Arc::new(InstallationStore::new(&context.paths));
    let installer = PackInstaller::new(Arc::clone(&modrinth), store, &context.paths, support);
    let installer = Arc::new(installer);
    let pack = match wanted {
        Err(file) => installer.open(file).await?,
        Ok((slug, id)) => {
            let version = match id {
                Some(id) => modrinth.versions(&[&id]).await?.into_iter().next(),
                None => installer.versions(&slug, None).await?.into_iter().next(),
            };
            let Some(version) = version else {
                eprintln!("{}", messages::no_pack_version(&slug));
                return Err(Told.into());
            };
            println!("{slug} {}", version.version_number);
            let mut job = installer.fetch(version, options.clone(), &Handle::current());
            follow(&mut job).await;
            job.wait().await?
        }
    };
    describe(&pack);
    let mut hosts = pack.plan.foreign_hosts(&answers.optional);
    hosts.retain(|host| !answers.allow_host.contains(host));
    if !hosts.is_empty() {
        eprintln!("{}", PackPlan::hosts_question(&hosts));
        eprintln!("Nothing was installed. --allow-host <host> is a yes to one.");
        return Err(Told.into());
    }
    let choices = Choices {
        optional: answers.optional,
        hosts: answers.allow_host,
    };
    let mut job = installer.install(pack, choices, options, &Handle::current());
    follow(&mut job).await;
    let made = job.wait().await?;
    println!("{}  {}", made.id, made.name);
    Ok(())
}

async fn search(modrinth: &Modrinth, text: String) -> anyhow::Result<()> {
    let search = Search {
        kind: Kind::Modpack,
        text,
        game: None,
        loaders: Vec::new(),
        offset: 0,
    };
    let page = modrinth.search(&search).await?;
    if page.hits.is_empty() {
        println!("No modpacks match \"{}\".", search.text);
    }
    for hit in &page.hits {
        println!(
            "{}  {}  by {}  {} downloads",
            hit.slug, hit.title, hit.author, hit.downloads
        );
    }
    Ok(())
}

fn describe(pack: &Pack) {
    let PackPlan {
        name,
        minecraft,
        loader,
        files,
        optional,
    } = &pack.plan;
    let loader = loader.as_ref();
    let loader = loader.map(|(kind, version)| format!(", {} {version}", kind.name()));
    println!(
        "{name}: Minecraft {minecraft}{}, {} files",
        loader.unwrap_or_default(),
        files.len()
    );
    for file in optional {
        println!("Optional: {}, {} bytes", file.path, file.size);
    }
}
