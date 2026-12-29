use prism_rust_core::installation::{Entry, InstallationStore};
use prism_rust_core::loader::LoaderKind;
use prism_rust_core::lock::DataLock;

use super::Context;
use super::loaders::{one_of, recommended};

/// List, make and delete installations
#[derive(clap::Args)]
pub struct Args {
    #[command(subcommand)]
    action: Action,
}

#[derive(clap::Subcommand)]
enum Action {
    /// Print each installation's id, name, version, mod loader and memory
    List,
    /// Make an installation. Nothing is downloaded until its first launch
    Create {
        name: String,
        /// A version id, as `versions` lists it. It is looked up at the first launch
        #[arg(long, value_name = "VERSION")]
        version: String,
        /// A mod loader to put on it at the first launch
        #[arg(long, value_parser = one_of(&[LoaderKind::Fabric, LoaderKind::Quilt]))]
        loader: Option<LoaderKind>,
        /// One that `loaders` lists, in place of the recommended one
        #[arg(long, value_name = "VERSION", requires = "loader")]
        loader_version: Option<String>,
        /// The most memory the game may use, in MiB, in place of the default
        #[arg(long, value_name = "MIB", value_parser = clap::value_parser!(u32).range(1..))]
        memory: Option<u32>,
    },
    /// Delete an installation with its worlds, mods and settings
    Delete { id: String },
}

pub async fn run(args: Args, context: &Context) -> anyhow::Result<()> {
    let store = InstallationStore::new(&context.paths);
    match args.action {
        Action::List => {
            let entries = store.list().await?;
            if entries.is_empty() {
                println!("No installations yet.");
            }
            for entry in &entries {
                println!("{}", line(entry));
            }
        }
        Action::Create {
            name,
            version,
            loader,
            loader_version,
            memory,
        } => {
            let _lock = DataLock::acquire(&context.paths)?;
            let loader = match (loader, loader_version) {
                (None, _) => None,
                (Some(kind), Some(own)) => Some((kind, own)),
                (Some(kind), None) => Some((kind, recommended(kind, &version, context).await?)),
            };
            let loader = loader.as_ref().map(|(kind, own)| (*kind, own.as_str()));
            let made = store
                .create_with_loader(&name, &version, loader, memory)
                .await?;
            println!("{}", line(&Entry::Ready(made)));
        }
        Action::Delete { id } => {
            let _lock = DataLock::acquire(&context.paths)?;
            store.delete(&id).await?;
            println!("Deleted {id}.");
        }
    }
    Ok(())
}

fn line(entry: &Entry) -> String {
    match entry {
        Entry::Ready(installation) => {
            let memory = match installation.memory_mb {
                Some(size) => format!("{size} MB"),
                None => "the default memory".to_owned(),
            };
            let loader = match installation.loader() {
                Some((kind, version)) => format!(", {} {version}", kind.name()),
                None => String::new(),
            };
            format!(
                "{}  {}: Minecraft {}{loader}, {memory}",
                installation.id,
                installation.name,
                installation.minecraft()
            )
        }
        Entry::Unusable { id, why } => format!("{id}  {}", why.sentence()),
    }
}
