//! Hides a player's sign-in in everything the launcher writes down.

use std::fmt;

use uuid::Uuid;

use crate::auth::Secret;

pub(super) const TOKEN: &str = "<ACCESS TOKEN>";
const SESSION: &str = "<SESSION ID>";
const PROFILE: &str = "<PROFILE ID>";

/// What to hide, and the word that stands there instead. They are Prism's words. An offline profile
/// has nothing to hide.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Mask(Vec<(String, &'static str)>);

impl Mask {
    /// For a Microsoft account. Without a token it plays in offline mode.
    pub fn new(uuid: Uuid, token: Option<&Secret>) -> Self {
        let mut hidden = Vec::new();
        hidden.extend(token.map(|token| (token.expose().to_owned(), TOKEN)));
        hidden.push((uuid.hyphenated().to_string(), PROFILE));
        hidden.push((uuid.simple().to_string(), PROFILE));
        // Last: by now both halves of a session are words, however the id was written.
        hidden.push((format!("token:{TOKEN}:{PROFILE}"), SESSION));
        Self(hidden)
    }

    pub fn apply(&self, text: &str) -> String {
        let mut masked = text.to_owned();
        for (hidden, word) in &self.0 {
            if masked.contains(hidden) {
                masked = masked.replace(hidden, word);
            }
        }
        masked
    }
}

impl fmt::Debug for Mask {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Mask(..)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_is_one_word_however_the_id_is_written() {
        let uuid = Uuid::from_u128(0xfa4e57e5_e000_4000_8000_00c0ffee0013);
        let mask = Mask::new(uuid, Some(&Secret::new("eyJ.t0ken")));
        assert_eq!(
            mask.apply(
                "eyJ.t0ken, token:eyJ.t0ken:fa4e57e5e0004000800000c0ffee0013, \
                 token:eyJ.t0ken:fa4e57e5-e000-4000-8000-00c0ffee0013, \
                 fa4e57e5e0004000800000c0ffee0013 token:other:fa4e57e5e0004000800000c0ffee0014"
            ),
            "<ACCESS TOKEN>, <SESSION ID>, <SESSION ID>, \
             <PROFILE ID> token:other:fa4e57e5e0004000800000c0ffee0014"
        );
        // In offline mode the token is \"0\", which is in half of all lines.
        assert_eq!(Mask::new(uuid, None).apply("100"), "100");
        assert_eq!(format!("{mask:?}"), "Mask(..)");
    }
}
