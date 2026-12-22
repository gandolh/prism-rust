//! One module per command, each with an `Args` and an `async fn run(Args, &Context)`.

pub mod download;
pub mod install;
pub mod java;
pub mod paths;
pub mod versions;

use prism_rust_core::paths::DataPaths;

/// What every command gets. Logging is on and the data folder exists. A command that writes the
/// data folder takes its `DataLock` first.
pub struct Context {
    pub paths: DataPaths,
}
