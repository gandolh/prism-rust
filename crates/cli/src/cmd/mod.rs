//! One module per command, each with an `Args` and an `async fn run(Args, &Context)`.

pub mod accounts;
pub mod download;
pub mod install;
pub mod installation;
pub mod java;
pub mod launch;
pub mod loaders;
pub mod modpack;
pub mod mods;
pub mod paths;
pub mod server;
pub mod sign_in;
pub mod versions;

use std::fmt;

use prism_rust_core::paths::DataPaths;

/// What every command gets. Logging is on and the data folder exists. A command that writes the
/// data folder takes its `DataLock` first.
pub struct Context {
    pub paths: DataPaths,
}

/// A command that failed and has said so itself: nothing is left to print, only the exit code.
#[derive(Debug)]
pub struct Told;

impl fmt::Display for Told {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the command said what happened")
    }
}

impl std::error::Error for Told {}
