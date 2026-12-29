//! Hides a player's sign-in in everything the launcher writes down.

use std::fmt;

use uuid::Uuid;

use crate::auth::Secret;

pub(super) const TOKEN: &str = "<ACCESS TOKEN>";
const SESSION: &str = "<SESSION ID>";
const PROFILE: &str = "<PROFILE ID>";
/// This much of a token's start tells it from other words.
const TOKEN_START: usize = 20;

/// What to hide, and the word that stands there instead. They are Prism's words. An offline profile
/// has nothing to hide.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Mask {
    hidden: Vec<(String, &'static str)>,
    /// Java cuts long lines in its crash report, which can leave a piece of the token.
    token_start: Option<String>,
}

impl Mask {
    /// For a Microsoft account. Without a token it plays in offline mode.
    pub fn new(uuid: Uuid, token: Option<&Secret>) -> Self {
        let mut hidden = Vec::new();
        hidden.extend(token.map(|token| (token.expose().to_owned(), TOKEN)));
        hidden.push((uuid.hyphenated().to_string(), PROFILE));
        hidden.push((uuid.simple().to_string(), PROFILE));
        // Last: by now both halves of a session are words, however the id was written.
        hidden.push((format!("token:{TOKEN}:{PROFILE}"), SESSION));
        let token_start = token
            .and_then(|token| token.expose().get(..TOKEN_START))
            .map(str::to_owned);
        Self {
            hidden,
            token_start,
        }
    }

    pub fn apply(&self, text: &str) -> String {
        let mut masked = text.to_owned();
        for (hidden, word) in &self.hidden {
            if masked.contains(hidden) {
                masked = masked.replace(hidden, word);
            }
        }
        match &self.token_start {
            Some(start) if masked.contains(start) => without_cut_tokens(&masked, start),
            _ => masked,
        }
    }
}

/// Hides everything from `start` to the end of the word.
fn without_cut_tokens(text: &str, start: &str) -> String {
    let mut masked = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(start) {
        masked += &rest[..at];
        masked += TOKEN;
        let piece = &rest[at..];
        rest = &piece[piece.find(char::is_whitespace).unwrap_or(piece.len())..];
    }
    masked + rest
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

    #[test]
    fn a_token_that_was_cut_is_hidden_to_the_end_of_its_word() {
        let token = "made-up.access-token.not-a-real-one";
        let mask = Mask::new(Uuid::nil(), Some(&Secret::new(token)));
        for (cut, masked) in [
            ("a made-up.access-token b", "a <ACCESS TOKEN> b"),
            ("token:made-up.access-token.no\n", "token:<ACCESS TOKEN>\n"),
            (
                "made-up.access-token.x made-up.access-token.not-a-real-one,made-up.access-token",
                "<ACCESS TOKEN> <ACCESS TOKEN>,<ACCESS TOKEN>",
            ),
            // Too short to be told from other words.
            ("made-up.access-toke", "made-up.access-toke"),
        ] {
            assert_eq!(mask.apply(cut), masked);
        }
    }
}
