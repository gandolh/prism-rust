use std::path::PathBuf;
use std::sync::Arc;

use prism_rust_core::build_info::{BuildInfo, user_agent};
use prism_rust_core::endpoints::Endpoints;
use prism_rust_core::installation::{Installation, InstallationStore};
use prism_rust_core::lock::DataLock;
use prism_rust_core::modplatform::made_for;
use prism_rust_core::modplatform::modrinth::{Kind, ModInstaller, Modrinth, Search};
use prism_rust_core::mods::{Added, Allow, ModInfo, ModStore, Question, accepted_loaders, doubles};
use prism_rust_core::net::client::{Client, ClientOptions};
use prism_rust_core::net::download::DownloadOptions;
use prism_rust_core::settings::Settings;
use tokio::runtime::Handle;

use super::{Context, Told};
use crate::messages;

/// List, find, add, switch and remove an installation's mods
#[derive(clap::Args)]
pub struct Args {
    #[command(subcommand)]
    action: Action,
}

#[derive(clap::Subcommand)]
enum Action {
    /// Print each mod's name, version, whether it fits the loader, on or off, and its file
    List { installation: String },
    /// Switch a mod on
    Enable {
        installation: String,
        /// The mod's file, as `list` prints it
        file: String,
    },
    /// Switch a mod off. Its file stays, with another name
    Disable {
        installation: String,
        /// The mod's file, as `list` prints it
        file: String,
    },
    /// Delete a mod's file
    Remove {
        installation: String,
        /// The mod's file, as `list` prints it
        file: String,
    },
    /// Copy a mod's .jar file into the installation
    Add {
        installation: String,
        file: PathBuf,
        /// Delete the files that hold the same mod or have the same name
        #[arg(long)]
        replace: bool,
        /// Add it even if it is made for another loader
        #[arg(long)]
        anyway: bool,
    },
    /// Find mods on Modrinth that run in the installation
    Search {
        installation: String,
        /// Empty for the most downloaded ones
        text: String,
    },
    /// Install a mod from Modrinth, with the mods it needs
    Install {
        installation: String,
        /// The mod's name in its address, as `search` prints it
        slug: String,
        /// The id of a version that runs in the installation, for another than the newest
        #[arg(long, value_name = "ID")]
        version: Option<String>,
    },
}

pub async fn run(args: Args, context: &Context) -> anyhow::Result<()> {
    let _lock = match args.action {
        Action::List { .. } | Action::Search { .. } => None,
        _ => Some(DataLock::acquire(&context.paths)?),
    };
    let installations = Arc::new(InstallationStore::new(&context.paths));
    let mods = Arc::new(ModStore::new(Arc::clone(&installations)));
    match args.action {
        Action::List { installation } => {
            let installation = installations.get(&installation).await?;
            let listed = mods.list(&installation).await?;
            if listed.is_empty() {
                println!("No mods yet.");
            }
            for one in &listed {
                println!("{}", line(one));
            }
            for sentence in doubles(&listed) {
                println!("{sentence}");
            }
        }
        Action::Enable { installation, file } => {
            let installation = installations.get(&installation).await?;
            let file = mods.set_enabled(&installation, &file, true).await?;
            println!("On: {file}");
        }
        Action::Disable { installation, file } => {
            let installation = installations.get(&installation).await?;
            let file = mods.set_enabled(&installation, &file, false).await?;
            println!("Off: {file}");
        }
        Action::Remove { installation, file } => {
            let installation = installations.get(&installation).await?;
            mods.remove(&installation, &file).await?;
            println!("Removed {file}.");
        }
        Action::Add {
            installation,
            file,
            replace,
            anyway,
        } => {
            let installation = installations.get(&installation).await?;
            let allow = Allow {
                replace,
                misfit: anyway,
            };
            match mods.add_file(&installation, &file, allow).await? {
                Added::Done(file) => println!("Added {file}."),
                Added::Ask(question) => {
                    let yes = match question {
                        Question::Misfit { .. } => "--anyway",
                        Question::Replace { .. } => "--replace",
                    };
                    eprintln!("{}", question.sentence());
                    eprintln!("Nothing was added. {yes} is a yes.");
                    return Err(Told.into());
                }
            }
        }
        Action::Search { installation, text } => {
            let installation = installations.get(&installation).await?;
            search(&installation, text, context).await?;
        }
        Action::Install {
            installation,
            slug,
            version,
        } => {
            let installation = installations.get(&installation).await?;
            install(&installation, &slug, version.as_deref(), mods, context).await?;
        }
    }
    Ok(())
}

fn modrinth(context: &Context) -> anyhow::Result<Modrinth> {
    let agent = user_agent(BuildInfo::current().ua_contact);
    let client = Client::new(Endpoints::live()?, &agent, ClientOptions::default())?;
    Ok(Modrinth::new(client, &context.paths))
}

async fn search(
    installation: &Installation,
    text: String,
    context: &Context,
) -> anyhow::Result<()> {
    let loaders = accepted_loaders(installation).to_vec();
    if loaders.is_empty() {
        eprintln!("{}", messages::ADD_A_LOADER);
        return Err(Told.into());
    }
    let search = Search {
        kind: Kind::Mod,
        text,
        game: Some(installation.minecraft().to_owned()),
        loaders,
        offset: 0,
    };
    let page = modrinth(context)?.search(&search).await?;
    if page.hits.is_empty() {
        let target = made_for(installation);
        println!("No mods match \"{}\" for {target}.", search.text);
    }
    for hit in &page.hits {
        println!(
            "{}  {}  by {}  {} downloads",
            hit.slug, hit.title, hit.author, hit.downloads
        );
    }
    Ok(())
}

async fn install(
    installation: &Installation,
    slug: &str,
    version: Option<&str>,
    mods: Arc<ModStore>,
    context: &Context,
) -> anyhow::Result<()> {
    let loaded = Settings::load(&context.paths)?;
    if let Some(warning) = loaded.warning {
        eprintln!("{}", messages::settings_warning(warning));
    }
    let installer = ModInstaller::new(Arc::new(modrinth(context)?), mods);
    let installer = Arc::new(installer);
    let plan = installer.plan_install(installation, slug, version).await?;
    for one in &plan.add {
        let (title, number) = (&one.title, &one.version.version_number);
        println!("To install: {title} {number}, {} bytes", one.size);
    }
    for one in &plan.already_there {
        println!("Already installed: {} ({})", one.title, one.file_name);
    }
    for one in &plan.switch_on {
        println!("Will be switched on: {} ({})", one.title, one.file_name);
    }
    if plan.add.is_empty() && plan.switch_on.is_empty() {
        return Ok(());
    }
    let options = DownloadOptions::new(&context.paths, loaded.settings.concurrent_downloads);
    let job = installer.run_install(plan, options, &Handle::current());
    let done = job.wait().await?;
    for file in &done.added {
        println!("Added {file}.");
    }
    for file in &done.switched_on {
        println!("On: {file}");
    }
    for kept in &done.kept {
        println!("{}", kept.sentence());
    }
    Ok(())
}

fn line(one: &ModInfo) -> String {
    let state = if one.enabled { "on" } else { "off" };
    let columns = [
        &one.name,
        one.version_text(),
        &one.fit_text(),
        state,
        &one.file_name,
    ];
    let said = columns.into_iter().filter(|text| !text.is_empty());
    said.collect::<Vec<_>>().join("  ")
}
