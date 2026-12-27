//! About, at the foot of the Settings screen.

/// A paragraph, and the words and address of a link under it.
pub struct Paragraph {
    pub text: &'static str,
    pub link: Option<(&'static str, &'static str)>,
}

pub const PARAGRAPHS: [Paragraph; 4] = [
    Paragraph {
        text: "Free software under the GNU General Public License, version 3 only. It comes with no \
               warranty.",
        link: Some((
            "Read the license",
            "https://www.gnu.org/licenses/gpl-3.0.html",
        )),
    },
    Paragraph {
        text: "Prism Launcher is the reference for Prism Rust's ideas.",
        link: Some(("Prism Launcher's website", "https://prismlauncher.org")),
    },
    Paragraph {
        text: "Prism Rust is not Prism Launcher. It is not affiliated with, or endorsed by, the Prism \
               Launcher project.",
        link: None,
    },
    Paragraph {
        text: "Not an official Minecraft product. Not approved by or associated with Mojang or \
               Microsoft. The game files are downloaded from Mojang's servers when a player installs a \
               version; this project never redistributes them.",
        link: None,
    },
];
