//! Where refresh tokens are kept: the system's password store, never a file.
//!
//! Windows limits the length of an entry, so a long secret is written in parts, on every system.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use keyring::Entry;

use super::Secret;

/// What the entries are listed under in the system's password store.
const SERVICE: &str = "PrismRust";
/// In characters. Windows takes 1,280 UTF-16 units.
const PART: usize = 1000;
/// How the Windows store writes ERROR_NOT_ENOUGH_MEMORY. Its error type is private, so the number can
/// only be read here.
const FULL_ON_WINDOWS: &str = "Windows error code 8";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreErrorKind {
    /// Windows' store takes no more entries, whoever made the ones it has.
    Full,
    /// This computer has no store, or it can't be opened. Nothing can be done with its entries.
    Missing,
    Other,
}

/// Holds the store's own words and not its error, whose `Debug` can show the bytes of a secret.
#[derive(Debug, thiserror::Error)]
#[error("{detail}")]
pub struct StoreError {
    kind: StoreErrorKind,
    detail: String,
}

impl StoreError {
    pub fn new(kind: StoreErrorKind, detail: impl Into<String>) -> Self {
        Self {
            kind,
            detail: detail.into(),
        }
    }

    pub fn kind(&self) -> StoreErrorKind {
        self.kind
    }
}

/// One secret for each key. Every call blocks: async code calls it inside `spawn_blocking`.
pub trait SecretStore: Send + Sync {
    fn get(&self, key: &str) -> Result<Option<Secret>, StoreError>;
    fn set(&self, key: &str, secret: &Secret) -> Result<(), StoreError>;
    /// Answers whether there was one.
    fn delete(&self, key: &str) -> Result<bool, StoreError>;
}

/// Windows' Credential Manager, macOS' Keychain, or the Secret Service of a Linux desktop.
#[derive(Debug, Clone, Copy, Default)]
pub struct KeyringStore;

impl SecretStore for KeyringStore {
    fn get(&self, key: &str) -> Result<Option<Secret>, StoreError> {
        match entry(key)?.get_password() {
            Ok(secret) => Ok(Some(Secret::new(secret))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(failed("reading", key, &err)),
        }
    }

    fn set(&self, key: &str, secret: &Secret) -> Result<(), StoreError> {
        let written = entry(key)?.set_password(secret.expose());
        written.map_err(|err| failed("writing", key, &err))
    }

    fn delete(&self, key: &str) -> Result<bool, StoreError> {
        match entry(key)?.delete_credential() {
            Ok(()) => Ok(true),
            Err(keyring::Error::NoEntry) => Ok(false),
            Err(err) => Err(failed("deleting", key, &err)),
        }
    }
}

fn entry(key: &str) -> Result<Entry, StoreError> {
    // `Entry::new` says only that there is no store. This says why.
    if let Err(err) = Entry::store_status() {
        let why = failed("opening", key, err);
        return Err(StoreError::new(StoreErrorKind::Missing, why.detail));
    }
    Entry::new(SERVICE, key).map_err(|err| failed("opening", key, &err))
}

fn failed(doing: &str, key: &str, err: &keyring::Error) -> StoreError {
    let kind = if cfg!(windows) && says_full(err) {
        StoreErrorKind::Full
    } else {
        StoreErrorKind::Other
    };
    StoreError::new(kind, format!("{doing} the entry {key}: {err}"))
}

fn says_full(err: &(dyn std::error::Error + 'static)) -> bool {
    let mut causes = std::iter::successors(Some(err), |err| err.source());
    causes.any(|cause| cause.to_string() == FULL_ON_WINDOWS)
}

/// Gone when the launcher closes.
#[derive(Debug, Default)]
pub struct MemoryStore {
    secrets: Mutex<HashMap<String, Secret>>,
}

impl MemoryStore {
    fn secrets(&self) -> MutexGuard<'_, HashMap<String, Secret>> {
        self.secrets.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl SecretStore for MemoryStore {
    fn get(&self, key: &str) -> Result<Option<Secret>, StoreError> {
        Ok(self.secrets().get(key).cloned())
    }

    fn set(&self, key: &str, secret: &Secret) -> Result<(), StoreError> {
        self.secrets().insert(key.to_owned(), secret.clone());
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<bool, StoreError> {
        Ok(self.secrets().remove(key).is_some())
    }
}

/// `<id>`, `<id>.1`, `<id>.2` and so on.
fn key(id: &str, part: usize) -> String {
    match part {
        0 => id.to_owned(),
        part => format!("{id}.{part}"),
    }
}

/// The first part starts with the number of parts and a line's end, so a secret can be read whole when
/// the number somebody wrote down elsewhere is old. No token has a line's end in it, which tells a
/// secret that was saved without its number.
fn split_count(first: &str) -> Option<(usize, &str)> {
    let (count, start) = first.split_once('\n')?;
    Some((count.parse().ok()?, start))
}

/// Why a secret isn't in the store.
pub(super) struct NotWritten {
    pub error: StoreError,
    /// The one from before can still be read: nothing was written over it.
    pub is_old_intact: bool,
}

/// Writes over the secret from before, however long that was, and answers in how many parts.
pub(super) fn write(
    store: &dyn SecretStore,
    id: &str,
    secret: &Secret,
) -> Result<usize, NotWritten> {
    let letters: Vec<char> = secret.expose().chars().collect();
    let parts = letters.chunks(PART);
    let count = parts.len();
    for (at, part) in parts.enumerate() {
        let mut entry = if at == 0 {
            format!("{count}\n")
        } else {
            String::new()
        };
        entry.extend(part);
        let part = Secret::new(entry);
        if let Err(error) = store.set(&key(id, at), &part) {
            if at > 0 {
                // A piece of each is no secret at all.
                delete_or_log(store, id, 0, count);
            }
            return Err(NotWritten {
                error,
                is_old_intact: at == 0,
            });
        }
    }
    delete_or_log(store, id, count, count);
    Ok(count)
}

/// How many parts the store itself says there are. 0 when it has no such secret, or doesn't say.
pub(super) fn count(store: &dyn SecretStore, id: &str) -> Result<usize, StoreError> {
    let first = store.get(id)?;
    let count = first.and_then(|first| split_count(first.expose()).map(|(count, _)| count));
    Ok(count.unwrap_or_default())
}

/// `None` when a part is missing. `known` counts only for a secret that was saved without its number.
pub(super) fn read(
    store: &dyn SecretStore,
    id: &str,
    known: usize,
) -> Result<Option<Secret>, StoreError> {
    let Some(first) = store.get(id)? else {
        return Ok(None);
    };
    let (parts, start) = split_count(first.expose()).unwrap_or((known, first.expose()));
    let mut whole = start.to_owned();
    for at in 1..parts {
        match store.get(&key(id, at))? {
            Some(part) => whole += part.expose(),
            None => return Ok(None),
        }
    }
    Ok((!whole.is_empty()).then(|| Secret::new(whole)))
}

/// Deletes the parts from `first` on: the `known` ones, and any after them that nobody counted.
pub(super) fn delete(
    store: &dyn SecretStore,
    id: &str,
    first: usize,
    known: usize,
) -> Result<(), StoreError> {
    let mut at = first;
    while store.delete(&key(id, at))? || at < known {
        at += 1;
    }
    Ok(())
}

fn delete_or_log(store: &dyn SecretStore, id: &str, first: usize, known: usize) {
    if let Err(err) = delete(store, id, first, known) {
        tracing::warn!("an old part of a sign-in stays in the password store: {err}");
    }
}

/// Whether the store keeps a secret of `length` characters and lets go of it again, and in how many
/// parts.
pub(super) fn try_out(
    store: &dyn SecretStore,
    id: &str,
    length: usize,
) -> Result<usize, StoreError> {
    let letters = (b'a'..=b'z').cycle().take(length).map(char::from);
    let secret = Secret::new(letters.collect::<String>());
    let parts = write(store, id, &secret).map_err(|not_written| not_written.error)?;
    let back = read(store, id, parts);
    delete(store, id, 0, parts)?;
    if back? == Some(secret) {
        Ok(parts)
    } else {
        let detail = format!("the entry {id} came back changed");
        Err(StoreError::new(StoreErrorKind::Other, detail))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stands for the Windows store's error, which nobody else can make.
    #[derive(Debug, thiserror::Error)]
    #[error("{0}")]
    struct Platform(&'static str);

    #[test]
    fn a_full_windows_store_is_told_from_other_failures() {
        let failure = |words| keyring::Error::PlatformFailure(Box::new(Platform(words)));
        assert!(says_full(&failure("Windows error code 8")));
        assert!(!says_full(&failure("Windows error code 80")));
        assert!(!says_full(&failure("Windows ERROR_INVALID_FLAGS")));
        assert!(!says_full(&keyring::Error::NoEntry));

        let kind = failed("writing", "probe", &failure("Windows error code 8")).kind();
        let expected = if cfg!(windows) {
            StoreErrorKind::Full
        } else {
            StoreErrorKind::Other
        };
        assert_eq!(kind, expected);
    }

    #[test]
    fn an_error_never_shows_the_bytes_it_stumbled_on() {
        let bytes = b"half a token".to_vec();
        let err = failed("reading", "1a2b3c4d", &keyring::Error::BadEncoding(bytes));
        assert_eq!(
            format!("{err}, {err:?}"),
            "reading the entry 1a2b3c4d: Password data is not valid UTF-8, \
             StoreError { kind: Other, detail: \"reading the entry 1a2b3c4d: \
             Password data is not valid UTF-8\" }"
        );
    }
}
