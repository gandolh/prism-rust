use prism_rust_core::error::ErrorKind;
use prism_rust_core::lock::DataLock;
use prism_rust_core::settings::Settings;

use super::Context;
use crate::messages;

/// Print where the data folder and its cache are, and what may go wrong there
#[derive(clap::Args)]
pub struct Args {}

pub async fn run(_args: Args, context: &Context) -> anyhow::Result<()> {
    let paths = &context.paths;
    println!("Data folder:   {}", paths.root.display());
    println!("Cache folder:  {}", paths.cache.display());
    println!(
        "Portable mode: {}",
        if paths.portable { "on" } else { "off" }
    );
    for warning in paths.warnings() {
        eprintln!("{}", messages::path_warning(warning));
    }

    // Loading may rename a broken settings file, so it needs the lock. A copy that holds the lock has
    // dealt with the file already, and this command has to work beside it.
    match DataLock::acquire(paths) {
        Ok(_lock) => {
            if let Some(warning) = Settings::load(paths)?.warning {
                eprintln!("{}", messages::settings_warning(warning));
            }
        }
        Err(err) if err.kind() == ErrorKind::AlreadyRunning => {}
        Err(err) => return Err(err.into()),
    }
    Ok(())
}
