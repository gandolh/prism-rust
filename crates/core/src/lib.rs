//! Every launcher rule, with no UI and no printing: the app and the dev CLI drive this crate.

#![forbid(unsafe_code)]
#![deny(clippy::print_stdout, clippy::print_stderr)]

pub mod error;
pub mod fs;
pub mod lock;
pub mod logs;
pub mod paths;
pub mod settings;
