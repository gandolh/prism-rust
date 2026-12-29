//! Every launcher rule, with no UI and no printing: the app and the dev CLI drive this crate.

#![forbid(unsafe_code)]
#![deny(clippy::print_stdout, clippy::print_stderr)]

pub mod auth;
pub mod build_info;
pub mod endpoints;
pub mod error;
pub mod fs;
pub mod install;
pub mod installation;
pub mod java;
pub mod launch;
pub mod loader;
pub mod lock;
pub mod logs;
pub mod meta;
pub mod modplatform;
pub mod mods;
pub mod net;
pub mod paths;
pub mod platform;
pub mod server;
pub mod settings;
pub mod task;
