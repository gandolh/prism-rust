use std::path::PathBuf;
use std::sync::Arc;

use prism_rust_core::installation::InstallationStore;
use prism_rust_core::lock::DataLock;
use prism_rust_core::mods::{Added, Allow, ModInfo, ModStore, Question, doubles};

use super::{Context, Told};

/// List, add, switch and remove an installation's mods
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
}

pub async fn run(args: Args, context: &Context) -> anyhow::Result<()> {
    let _lock = match args.action {
        Action::List { .. } => None,
        _ => Some(DataLock::acquire(&context.paths)?),
    };
    let installations = Arc::new(InstallationStore::new(&context.paths));
    let mods = ModStore::new(Arc::clone(&installations));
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
