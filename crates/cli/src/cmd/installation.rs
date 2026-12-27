use prism_rust_core::installation::{Entry, InstallationStore};
use prism_rust_core::lock::DataLock;

use super::Context;

/// List, make and delete installations
#[derive(clap::Args)]
pub struct Args {
    #[command(subcommand)]
    action: Action,
}

#[derive(clap::Subcommand)]
enum Action {
    /// Print each installation's id, name, version and memory
    List,
    /// Make an installation. Nothing is downloaded until its first launch
    Create {
        name: String,
        /// A version id, as `versions` lists it. It is looked up at the first launch
        #[arg(long, value_name = "VERSION")]
        version: String,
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
            memory,
        } => {
            let _lock = DataLock::acquire(&context.paths)?;
            let made = store.create(&name, &version, memory).await?;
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
            format!(
                "{}  {}: Minecraft {}, {memory}",
                installation.id,
                installation.name,
                installation.minecraft()
            )
        }
        Entry::Unusable { id, why } => format!("{id}  {}", why.sentence()),
    }
}
