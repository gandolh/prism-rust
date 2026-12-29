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
    ("Installations", ""),
    ("Mods", ""),
    ("Servers", servers::NOTE),
    ("Accounts", accounts::NOTE),
    ("Settings", ""),
];
/// Their places in it.
pub const PLAY: i32 = 0;
pub const INSTALLATIONS: i32 = 1;
pub const MODS: i32 = 2;

/// A row of a picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// What the picker answers with. Two rows may read the same.
    pub id: String,
    pub text: String,
    /// Beside the text, in a quieter style.
    pub note: String,
    /// It is there to be read, with the note saying why it can't be picked.
    pub blocked: bool,
}

impl Choice {
    pub fn new(id: impl Into<String>, text: impl Into<String>, note: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            note: note.into(),
            blocked: false,
        }
    }
}
