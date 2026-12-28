//! Playing without an account, for development builds.

use md5::{Digest, Md5};
use uuid::{Builder, Uuid};

use super::args::Player;
use super::mask::Mask;
use crate::error::{Error, ErrorKind};

/// What the game gets in place of a token and of a session. No server takes them.
pub(super) const NO_TOKEN: &str = "0";
pub(super) const NO_SESSION: &str = "-";

/// What the game is told about a player who has no account.
pub fn player(name: &str) -> Result<Player, Error> {
    check_name(name)?;
    Ok(Player {
        name: name.to_owned(),
        uuid: offline_uuid(name),
        access_token: NO_TOKEN.to_owned(),
        session: NO_SESSION.to_owned(),
        user_type: "offline",
        mask: Mask::default(),
    })
}

/// Mojang's rule for player names.
pub fn check_name(name: &str) -> Result<(), Error> {
    let allowed = |char: char| char.is_ascii_alphanumeric() || char == '_';
    if (3..=16).contains(&name.len()) && name.chars().all(allowed) {
        return Ok(());
    }
    Err(Error::new(
        ErrorKind::Invalid,
        "A player name has 3 to 16 letters, digits or underscores.",
    ))
}

/// The id the game itself gives such a player: Java's `nameUUIDFromBytes`, which hashes the text with
/// no namespace, so `Uuid::new_v3` gives another one.
pub fn offline_uuid(name: &str) -> Uuid {
    let digest = Md5::digest(format!("OfflinePlayer:{name}"));
    Builder::from_md5_bytes(digest.into()).into_uuid()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_gets_the_id_java_gives_it() {
        for (name, uuid) in [
            ("Steve", "5627dd98-e6be-3c21-b8a8-e92344183641"),
            ("Alex", "36532b5e-c442-3dbb-a24c-c7e55d0f979a"),
        ] {
            assert_eq!(offline_uuid(name).to_string(), uuid);
        }
    }

    #[test]
    fn names_have_3_to_16_letters_digits_or_underscores() {
        for name in ["abc", "Sixteen_Letters1"] {
            check_name(name).unwrap();
        }
        for name in ["ab", "Seventeen_Letters", "a-name", "Ștefan", "a b c", ""] {
            let err = check_name(name).unwrap_err();
            assert_eq!(err.kind(), ErrorKind::Invalid, "{name}");
            assert_eq!(
                err.sentence(),
                "A player name has 3 to 16 letters, digits or underscores."
            );
        }
    }
}
