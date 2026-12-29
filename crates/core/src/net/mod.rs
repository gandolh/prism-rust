//! Talking to servers: one HTTP client, and the engine that downloads and checks files.

pub mod client;
pub mod download;
mod files_cache;
mod verify;

pub use reqwest::Url;
