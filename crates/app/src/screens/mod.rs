//! The screens, without the window: what each one shows and does. The window's side is in `app.rs`.

pub mod about;
pub mod accounts;
pub mod installations;
pub mod mods;
pub mod play;
pub mod servers;
pub mod settings;

/// The sidebar's names from top to bottom, and what a screen says while it isn't built.
pub const PAGES: [(&str, &str); 6] = [
    ("Play", ""),
    ("Installations", installations::NOTE),
    ("Mods", mods::NOTE),
    ("Servers", servers::NOTE),
    ("Accounts", accounts::NOTE),
    ("Settings", settings::NOTE),
];
