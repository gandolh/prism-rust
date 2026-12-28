//! The player's accounts: who they are, which one plays, and signing in again before a start.
//!
//! `accounts.toml` holds what may be read by anybody. A refresh token goes into the system's
//! password store ([`secret_store`](super::secret_store)), or stays in memory where there is none. A
//! Minecraft token never leaves the memory.

mod file;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};
use tracing::Instrument;
use uuid::Uuid;

use self::file::{Contents, FILE, FORMAT_VERSION};
use super::chain::{self, Profile, SignedIn};
use super::secret_store::{
    self, KeyringStore, MemoryStore, NotWritten, SecretStore, StoreError, StoreErrorKind,
};
use super::{ChainConfig, Kind, Secret, random};
use crate::error::{Error, ErrorKind};
use crate::fs::{Stored, read_with_backup, rename_retry, write_atomic};
use crate::launch::LaunchProfile;
use crate::launch::offline::{check_name, offline_uuid};
use crate::paths::DataPaths;

/// A Minecraft token lives a day. With less than this left, a start gets a new one.
const ENOUGH_LEFT: Duration = Duration::from_secs(12 * 60 * 60);
/// What a password store keeps for a moment, to show that it works.
const PROBE: &str = "probe";
/// Longer than the refresh tokens people have seen, so that it takes three parts.
const CHECK_LENGTH: usize = 3000;

const NO_KEYRING: &str = "This computer has no password store, so Prism Rust can't remember your \
    sign-in. You'll sign in again next time you open it.";
const WRITE_FAILED: &str = "Couldn't save your sign-in in the system's password store. You'll sign \
    in again next time you open it.";
const STORE_FULL: &str = "Windows' password store is full, so your sign-in can't be saved. You'll \
    sign in again next time you open Prism Rust. To fix it, open Credential Manager, then Windows \
    Credentials, and remove entries you no longer use.";
const READ_FAILED: &str = "Couldn't read your sign-in from the system's password store. Unlock it, \
    then try again.";
const DELETE_FAILED: &str = "Couldn't delete your sign-in from the system's password store. Unlock \
    it, then try again.";
const SIGN_IN_LEFT: &str = "The account is removed, but its saved sign-in couldn't be deleted: no \
    password store answers on this computer now. If yours comes back, delete the PrismRust entries \
    in it.";
const NOT_SAVED: &str = "Couldn't save the list of accounts, so a change to yours may be lost when \
    Prism Rust closes. Check that the disk has space and that Prism Rust may write to its data \
    folder.";
const OFFLINE_MODE: &str = "Couldn't reach Microsoft, so the game starts in offline mode. \
    Singleplayer works; online servers will refuse you.";
const NO_ACCOUNT: &str = "Add your Microsoft account in Accounts to play.";
const OFFLINE_LOCKED: &str = "Offline profiles need a Microsoft account that owns Minecraft.";
const NOT_OWNED: &str = "This Microsoft account doesn't own Minecraft: Java Edition. Sign in with \
    the account that bought it.";
const BROKEN_FILE: &str = "The list of accounts couldn't be read, so it starts empty. The old file \
    was kept as accounts.toml.broken.";
const NEWER_FILE: &str =
    "accounts.toml was saved by a newer Prism Rust; changes to your accounts won't be saved.";

/// When somebody may play without a Microsoft account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfflinePolicy {
    /// For the dev CLI and development builds.
    Always,
    /// For release builds: only while an account that owns the game is in the list.
    NeedsOwnedAccount,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Account {
    pub id: String,
    pub name: String,
    pub uuid: Uuid,
    pub kind: AccountKind,
    /// Keys of its entry in the file that this version doesn't know.
    extra: toml::Table,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountKind {
    Microsoft(MicrosoftAccount),
    Offline,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MicrosoftAccount {
    /// As Minecraft's services last said.
    pub owns_game: bool,
    /// When they said so, in seconds since 1970.
    pub checked_at: u64,
    /// Of the build that signed it in. Another build can't use its refresh token.
    client_id_hash: String,
    /// How many entries of the password store hold a refresh token, an old one too. 0 when none does.
    secret_parts: usize,
    /// Its saved sign-in is gone, expired or another build's. Not in the file.
    pub needs_sign_in: bool,
}

impl Account {
    fn owns_game(&self) -> bool {
        matches!(&self.kind, AccountKind::Microsoft(microsoft) if microsoft.owns_game)
    }

    fn microsoft_mut(&mut self) -> Option<&mut MicrosoftAccount> {
        match &mut self.kind {
            AccountKind::Microsoft(microsoft) => Some(microsoft),
            AccountKind::Offline => None,
        }
    }
}

/// What [`AccountList::load`] found.
pub struct LoadedAccounts {
    pub accounts: AccountList,
    /// For the player, as they stand.
    pub warnings: Vec<&'static str>,
}

/// What [`AccountList::add_microsoft`] did.
#[derive(Debug)]
pub struct Added {
    pub account: Account,
    /// For the player: the account plays now, and won't be signed in after a restart.
    pub warning: Option<&'static str>,
}

/// What [`AccountList::remove`] did.
#[derive(Debug)]
#[must_use]
pub struct Removed {
    /// For the player: the account is gone, and its saved sign-in is still in the password store.
    pub warning: Option<&'static str>,
}

/// How an account plays this time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Session {
    Online {
        profile: Profile,
        token: Secret,
    },
    /// A Microsoft account whose services can't be reached.
    OfflineMode {
        profile: Profile,
    },
    /// An offline profile.
    Offline {
        name: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ready {
    pub session: Session,
    /// For the player, as they stand.
    pub warnings: Vec<&'static str>,
}

/// The one way to the accounts. A clone is the same list.
#[derive(Clone)]
pub struct AccountList {
    shared: Arc<Shared>,
}

struct Shared {
    file: PathBuf,
    config: ChainConfig,
    policy: OfflinePolicy,
    keyring: Box<dyn SecretStore>,
    /// How it did when it was tried out at the start. One that failed is only asked to delete.
    is_keyring_working: bool,
    /// The refresh tokens the keyring doesn't have, whole, by account.
    unsaved: MemoryStore,
    data: Mutex<Data>,
    /// Held through a change and its file.
    changing: Mutex<()>,
    /// Held through a refresh: a second start waits for the first one's token.
    refreshing: tokio::sync::Mutex<()>,
}

#[derive(Clone)]
struct Data {
    contents: Contents,
    /// By account.
    minecraft: HashMap<String, MinecraftToken>,
}

#[derive(Clone)]
struct MinecraftToken {
    token: Secret,
    expires_at: SystemTime,
}

impl AccountList {
    /// Tries `store` out, with an entry that is gone again afterwards. A file nobody can read is
    /// renamed out of the way: hold the [`DataLock`](crate::lock::DataLock) for as long as the list
    /// lives.
    pub async fn load(
        paths: &DataPaths,
        config: ChainConfig,
        policy: OfflinePolicy,
        store: impl SecretStore + 'static,
    ) -> Result<LoadedAccounts, Error> {
        let file = paths.root.join(FILE);
        blocking(move || {
            let mut warnings = Vec::new();
            let mut contents = read_file(&file, &mut warnings)?;
            let tried = secret_store::try_out(&store, PROBE, PROBE.len());
            let is_keyring_working = tried.is_ok();
            if let Err(err) = tried {
                tracing::warn!("sign-ins are kept for this session only: {err}");
                warnings.push(no_store(&err));
            }
            let own_hash = config.client_id.as_ref().map(hash_of);
            for Account { id, kind, .. } in &mut contents.accounts {
                if let AccountKind::Microsoft(microsoft) = kind {
                    if is_keyring_working && microsoft.secret_parts == 0 {
                        microsoft.secret_parts = unlisted_parts(&store, id);
                    }
                    microsoft.needs_sign_in = !is_keyring_working
                        || microsoft.secret_parts == 0
                        || own_hash.as_ref() != Some(&microsoft.client_id_hash);
                }
            }
            let data = Data {
                contents,
                minecraft: HashMap::new(),
            };
            let shared = Shared {
                file,
                config,
                policy,
                keyring: Box::new(store),
                is_keyring_working,
                unsaved: MemoryStore::default(),
                data: Mutex::new(data),
                changing: Mutex::default(),
                refreshing: tokio::sync::Mutex::default(),
            };
            let accounts = Self {
                shared: Arc::new(shared),
            };
            Ok(LoadedAccounts { accounts, warnings })
        })
        .await
    }

    /// In the order they were added.
    pub fn list(&self) -> Vec<Account> {
        lock(&self.shared.data).contents.accounts.clone()
    }

    pub fn active(&self) -> Option<Account> {
        let data = lock(&self.shared.data);
        let active = data.contents.active.as_deref()?;
        data.account(active).cloned()
    }

    /// What Play starts with. Without an account, the error says what to do.
    pub fn active_profile(&self) -> Result<LaunchProfile, Error> {
        let active = self.active().ok_or_else(no_account)?;
        Ok(LaunchProfile::Account { id: active.id })
    }

    /// Whether an offline profile may be added, and may play.
    pub fn can_use_offline(&self) -> bool {
        let data = lock(&self.shared.data);
        self.shared.policy == OfflinePolicy::Always
            || data.contents.accounts.iter().any(Account::owns_game)
    }

    pub(crate) fn check_offline(&self) -> Result<(), Error> {
        if self.can_use_offline() {
            Ok(())
        } else {
            Err(Error::new(ErrorKind::Invalid, OFFLINE_LOCKED))
        }
    }

    /// `false` when a sign-in lasts only until the launcher closes.
    pub fn keyring_available(&self) -> bool {
        self.shared.is_keyring_working
    }

    /// Adds the account, or signs a listed one in anew. The first account becomes the active one.
    pub async fn add_microsoft(&self, signed_in: SignedIn) -> Result<Added, Error> {
        self.change(move |shared, data| {
            let SignedIn { profile, .. } = &signed_in;
            let mut listed = data.with_uuid(profile.uuid).cloned();
            let is_new = listed.is_none();
            let known_parts = listed.as_mut().and_then(Account::microsoft_mut);
            let mut microsoft = MicrosoftAccount {
                owns_game: true,
                checked_at: now(),
                client_id_hash: hash_of(&signed_in.client_id),
                secret_parts: known_parts.map_or(0, |known| known.secret_parts),
                needs_sign_in: false,
            };
            let (id, extra) = match listed {
                Some(listed) => (listed.id, listed.extra),
                None => (data.new_id()?, toml::Table::new()),
            };
            let warning = shared.keep(&id, &signed_in.refresh_token, &mut microsoft);
            let account = Account {
                id,
                name: profile.name.clone(),
                uuid: profile.uuid,
                kind: AccountKind::Microsoft(microsoft),
                extra,
            };
            data.put(account.clone());
            data.minecraft
                .insert(account.id.clone(), minecraft_token(&signed_in));
            shared.write(&data.contents).inspect_err(|_| {
                // Nobody would ever find it again.
                if is_new && let Err(err) = shared.forget(&account) {
                    tracing::warn!("a sign-in stays in the password store, without account: {err}");
                }
            })?;
            Ok(Added { account, warning })
        })
        .await
    }

    /// The same name again is the same profile.
    pub async fn add_offline(&self, name: &str) -> Result<Account, Error> {
        self.check_offline()?;
        check_name(name)?;
        let profile = Profile {
            uuid: offline_uuid(name),
            name: name.to_owned(),
        };
        self.change(move |shared, data| {
            if let Some(listed) = data.with_uuid(profile.uuid) {
                return Ok(listed.clone());
            }
            let account = Account {
                id: data.new_id()?,
                name: profile.name,
                uuid: profile.uuid,
                kind: AccountKind::Offline,
                extra: toml::Table::new(),
            };
            data.put(account.clone());
            shared.write(&data.contents)?;
            Ok(account)
        })
        .await
    }

    /// Deletes the saved sign-in too: an account whose sign-in the password store won't let go of stays
    /// in the list. After the active account, the first one left is active.
    pub async fn remove(&self, id: &str) -> Result<Removed, Error> {
        let id = id.to_owned();
        self.change(move |shared, data| {
            let account = data.account(&id).ok_or_else(|| unknown(&id))?.clone();
            let warning = match shared.forget(&account) {
                Ok(()) => None,
                // Trying again wouldn't help.
                Err(err) if err.kind() == StoreErrorKind::Missing => {
                    tracing::warn!("a sign-in may stay in the password store: {err}");
                    let _ = shared.unsaved.delete(&id);
                    Some(SIGN_IN_LEFT)
                }
                Err(err) => {
                    let refused = Error::new(ErrorKind::Invalid, DELETE_FAILED);
                    return Err(refused.with_source(err));
                }
            };
            data.minecraft.remove(&id);
            data.contents.accounts.retain(|account| account.id != id);
            data.contents.check_active();
            shared.write(&data.contents)?;
            Ok(Removed { warning })
        })
        .await
    }

    pub async fn set_active(&self, id: &str) -> Result<(), Error> {
        let id = id.to_owned();
        self.change(move |shared, data| {
            data.account(&id).ok_or_else(|| unknown(&id))?;
            data.contents.active = Some(id);
            shared.write(&data.contents)
        })
        .await
    }

    /// Gets an account ready to play. A Microsoft account whose Minecraft token is missing or old is
    /// signed in again. That goes on when this is dropped, so that the new refresh token is saved.
    pub async fn sign_in(&self, id: &str) -> Result<Ready, Error> {
        let account = self.account(id)?;
        if account.kind == AccountKind::Offline {
            self.check_offline()?;
            let session = Session::Offline { name: account.name };
            return Ok(Ready {
                session,
                warnings: Vec::new(),
            });
        }
        let (list, id) = (self.clone(), id.to_owned());
        let refresh = async move { list.refresh(&id).await };
        let refreshed = tokio::spawn(refresh.in_current_span()).await;
        refreshed.unwrap_or_else(|err| Err(stopped(err)))
    }

    async fn refresh(&self, id: &str) -> Result<Ready, Error> {
        let _turn = self.shared.refreshing.lock().await;
        let account = self.account(id)?;
        let profile = Profile {
            uuid: account.uuid,
            name: account.name.clone(),
        };
        if let Some(token) = self.token_with_enough_left(id) {
            return Ok(Ready {
                session: Session::Online { profile, token },
                warnings: Vec::new(),
            });
        }
        let AccountKind::Microsoft(microsoft) = &account.kind else {
            return Err(unknown(id));
        };
        if self.shared.config.client_id.is_none() {
            return Err(
                super::Error::new(Kind::NotAvailable, "this build has no client ID").into(),
            );
        }
        if microsoft.needs_sign_in {
            return Err(expired(&account.name));
        }
        let Some(refresh_token) = self.refresh_token(&account).await? else {
            self.expire(id).await?;
            return Err(expired(&account.name));
        };

        let started = Instant::now();
        let refreshed = chain::refresh(&self.shared.config, &refresh_token).await;
        let took = started.elapsed().as_millis();
        tracing::info!("refreshing the sign-in took {took} ms");
        let mut warnings = Vec::new();
        // First, and whatever came after it: the one before expires sooner.
        if let Some(new) = refreshed.refresh_token {
            warnings.extend(self.save_refreshed(id, new).await?);
        }
        let err = match refreshed.result {
            Ok(signed_in) => {
                let session = Session::Online {
                    profile: signed_in.profile.clone(),
                    token: signed_in.minecraft_token.clone(),
                };
                warnings.extend(self.save_signed_in(id, signed_in).await?);
                // The list may have failed twice.
                warnings.dedup();
                // Removed while Microsoft was answering: then it doesn't play either.
                self.account(id)?;
                return Ok(Ready { session, warnings });
            }
            Err(err) => err,
        };
        match err.kind() {
            Kind::Offline | Kind::ServiceDown | Kind::RateLimited if microsoft.owns_game => {
                tracing::warn!(
                    error = &err as &dyn std::error::Error,
                    "the game starts in offline mode"
                );
                warnings.push(OFFLINE_MODE);
                let session = Session::OfflineMode { profile };
                Ok(Ready { session, warnings })
            }
            Kind::SignInAgain => {
                self.expire(id).await?;
                Err(expired(&account.name).with_source(err))
            }
            Kind::NotOwned => {
                self.lose_the_game(id).await?;
                Err(Error::new(ErrorKind::Invalid, NOT_OWNED).with_source(err))
            }
            _ => Err(err.into()),
        }
    }

    fn account(&self, id: &str) -> Result<Account, Error> {
        let data = lock(&self.shared.data);
        data.account(id).cloned().ok_or_else(|| unknown(id))
    }

    fn token_with_enough_left(&self, id: &str) -> Option<Secret> {
        let data = lock(&self.shared.data);
        let minecraft = data.minecraft.get(id)?;
        let left = minecraft.expires_at.duration_since(SystemTime::now());
        let is_enough = left.is_ok_and(|left| left >= ENOUGH_LEFT);
        is_enough.then(|| minecraft.token.clone())
    }

    async fn refresh_token(&self, account: &Account) -> Result<Option<Secret>, Error> {
        let (shared, account) = (Arc::clone(&self.shared), account.clone());
        blocking(move || {
            shared
                .refresh_token(&account)
                .map_err(|err| Error::new(ErrorKind::Invalid, READ_FAILED).with_source(err))
        })
        .await
    }

    /// Answers with warnings for the player, as every [`note`](Self::note) does.
    async fn save_refreshed(&self, id: &str, token: Secret) -> Result<Vec<&'static str>, Error> {
        self.note(id, move |shared, data, id| {
            // Removed while Microsoft was answering: then nothing of it may be saved.
            let mut account = data.account(id)?.clone();
            let warning = shared.keep(id, &token, account.microsoft_mut()?);
            data.put(account);
            warning
        })
        .await
    }

    async fn save_signed_in(
        &self,
        id: &str,
        signed_in: SignedIn,
    ) -> Result<Vec<&'static str>, Error> {
        self.note(id, move |_, data, id| {
            let mut account = data.account(id)?.clone();
            let microsoft = account.microsoft_mut()?;
            microsoft.owns_game = true;
            microsoft.checked_at = now();
            account.name.clone_from(&signed_in.profile.name);
            data.put(account);
            let minecraft = minecraft_token(&signed_in);
            data.minecraft.insert(id.to_owned(), minecraft);
            None
        })
        .await
    }

    /// Its saved sign-in is no good any more. The start is refused, and that is all the player hears.
    async fn expire(&self, id: &str) -> Result<(), Error> {
        self.note(id, |shared, data, id| {
            let mut account = data.account(id)?.clone();
            let forgotten = shared.forget(&account);
            let microsoft = account.microsoft_mut()?;
            microsoft.needs_sign_in = true;
            match forgotten {
                Ok(()) => microsoft.secret_parts = 0,
                // Its count stays too, so that it goes with the account at the latest.
                Err(err) => {
                    tracing::warn!("an expired sign-in stays in the password store: {err}");
                }
            }
            data.put(account);
            data.minecraft.remove(id);
            None
        })
        .await?;
        Ok(())
    }

    async fn lose_the_game(&self, id: &str) -> Result<(), Error> {
        self.note(id, |_, data, id| {
            let mut account = data.account(id)?.clone();
            let microsoft = account.microsoft_mut()?;
            microsoft.owns_game = false;
            microsoft.checked_at = now();
            data.put(account);
            data.minecraft.remove(id);
            None
        })
        .await?;
        Ok(())
    }

    /// Changes the list and its file for the player: when the file can't be written, nothing has
    /// changed. `change` writes the file.
    async fn change<T: Send + 'static>(
        &self,
        change: impl FnOnce(&Shared, &mut Data) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, Error> {
        let shared = Arc::clone(&self.shared);
        blocking(move || {
            let _turn = lock(&shared.changing);
            let mut data = lock(&shared.data).clone();
            if data.contents.format_version > FORMAT_VERSION {
                return Err(Error::new(ErrorKind::Unsupported, NEWER_FILE));
            }
            let result = change(&shared, &mut data)?;
            *lock(&shared.data) = data;
            Ok(result)
        })
        .await
    }

    /// Takes down what a sign-in brought. It is true whether or not the file can be written, so a
    /// failure there is one more warning for the player and the start goes on.
    async fn note(
        &self,
        id: &str,
        change: impl FnOnce(&Shared, &mut Data, &str) -> Option<&'static str> + Send + 'static,
    ) -> Result<Vec<&'static str>, Error> {
        let (shared, id) = (Arc::clone(&self.shared), id.to_owned());
        blocking(move || {
            let _turn = lock(&shared.changing);
            let before = lock(&shared.data).clone();
            let mut data = before.clone();
            let mut warnings = Vec::from_iter(change(&shared, &mut data, &id));
            if data.contents != before.contents
                && let Err(err) = shared.write(&data.contents)
            {
                tracing::warn!(
                    error = &err as &dyn std::error::Error,
                    "the accounts couldn't be saved"
                );
                warnings.push(match err.kind() {
                    ErrorKind::Unsupported => NEWER_FILE,
                    _ => NOT_SAVED,
                });
            }
            *lock(&shared.data) = data;
            Ok(warnings)
        })
        .await
    }
}

impl Shared {
    /// Keeps a refresh token, in memory if it can't be saved, and says so in `microsoft`. Answers with
    /// a warning for the player.
    fn keep(
        &self,
        id: &str,
        token: &Secret,
        microsoft: &mut MicrosoftAccount,
    ) -> Option<&'static str> {
        if !self.is_keyring_working {
            // The count stays: it is of the token from before, which nobody has deleted.
            self.keep_in_memory(id, token);
            return None;
        }
        match secret_store::write(&*self.keyring, id, token) {
            Ok(parts) => {
                let length = token.expose().chars().count();
                tracing::info!("refresh token stored: {length} characters in {parts} parts");
                microsoft.secret_parts = parts;
                // It may have the one from before.
                let _ = self.unsaved.delete(id);
                None
            }
            Err(NotWritten {
                error,
                is_old_intact,
            }) => {
                tracing::warn!("a sign-in is kept for this session only: {error}");
                if !is_old_intact {
                    microsoft.secret_parts = 0;
                }
                self.keep_in_memory(id, token);
                Some(match error.kind() {
                    StoreErrorKind::Full => STORE_FULL,
                    StoreErrorKind::Missing | StoreErrorKind::Other => WRITE_FAILED,
                })
            }
        }
    }

    fn keep_in_memory(&self, id: &str, token: &Secret) {
        // Memory refuses nothing.
        let _ = self.unsaved.set(id, token);
    }

    fn refresh_token(&self, account: &Account) -> Result<Option<Secret>, StoreError> {
        let AccountKind::Microsoft(microsoft) = &account.kind else {
            return Ok(None);
        };
        if let Some(unsaved) = self.unsaved.get(&account.id)? {
            return Ok(Some(unsaved));
        }
        if !self.is_keyring_working {
            return Ok(None);
        }
        secret_store::read(&*self.keyring, &account.id, microsoft.secret_parts)
    }

    /// A keyring that failed at the start is still asked: a full one takes nothing new and lets go of
    /// the old. Its refusal counts when the list says that it has something.
    fn forget(&self, account: &Account) -> Result<(), StoreError> {
        if let AccountKind::Microsoft(microsoft) = &account.kind {
            let known = microsoft.secret_parts;
            let deleted = secret_store::delete(&*self.keyring, &account.id, 0, known);
            if self.is_keyring_working || known > 0 {
                deleted?;
            }
            self.unsaved.delete(&account.id)?;
        }
        Ok(())
    }

    fn write(&self, contents: &Contents) -> Result<(), Error> {
        if contents.format_version > FORMAT_VERSION {
            return Err(Error::new(ErrorKind::Unsupported, NEWER_FILE));
        }
        write_atomic(&self.file, contents.to_toml()?.as_bytes())
    }
}

impl Data {
    fn account(&self, id: &str) -> Option<&Account> {
        self.contents
            .accounts
            .iter()
            .find(|account| account.id == id)
    }

    fn with_uuid(&self, uuid: Uuid) -> Option<&Account> {
        self.contents
            .accounts
            .iter()
            .find(|account| account.uuid == uuid)
    }

    fn new_id(&self) -> Result<String, Error> {
        loop {
            let id = format!("{:08x}", u32::from_be_bytes(random()?));
            if self.account(&id).is_none() {
                return Ok(id);
            }
        }
    }

    /// In the place of the one with its id, or as the last one.
    fn put(&mut self, account: Account) {
        let accounts = &mut self.contents.accounts;
        match accounts.iter_mut().find(|listed| listed.id == account.id) {
            Some(listed) => *listed = account,
            None => accounts.push(account),
        }
        self.contents.check_active();
    }
}

/// Stores a long made-up secret in the system's password store, reads it back and deletes it. Answers
/// in how many parts; the error says what the player would hear.
pub async fn check_keyring() -> Result<usize, Error> {
    blocking(|| {
        secret_store::try_out(&KeyringStore, "check", CHECK_LENGTH)
            .map_err(|err| Error::new(ErrorKind::Unsupported, no_store(&err)).with_source(err))
    })
    .await
}

pub(crate) fn no_account() -> Error {
    Error::new(ErrorKind::Invalid, NO_ACCOUNT)
}

/// For an account whose sign-in the file doesn't know of: the file may be older than the store, when it
/// couldn't be written.
fn unlisted_parts(store: &dyn SecretStore, id: &str) -> usize {
    secret_store::count(store, id).unwrap_or_else(|err| {
        tracing::warn!("a sign-in may be in the password store, unread: {err}");
        0
    })
}

fn no_store(err: &StoreError) -> &'static str {
    match err.kind() {
        StoreErrorKind::Full => STORE_FULL,
        StoreErrorKind::Missing | StoreErrorKind::Other => NO_KEYRING,
    }
}

fn expired(name: &str) -> Error {
    let words = format!("Your sign-in for {name} has expired. Sign in again in Accounts.");
    Error::new(ErrorKind::Invalid, words)
}

fn unknown(id: &str) -> Error {
    let words = format!("There is no account with the id {id}.");
    Error::new(ErrorKind::Invalid, words)
}

fn minecraft_token(signed_in: &SignedIn) -> MinecraftToken {
    MinecraftToken {
        token: signed_in.minecraft_token.clone(),
        expires_at: signed_in.expires_at,
    }
}

/// Enough to tell builds apart, and not the ID itself.
fn hash_of(client_id: &Secret) -> String {
    let digest = Sha256::digest(client_id.expose());
    let start = digest.iter().take(8);
    start.map(|byte| format!("{byte:02x}")).collect()
}

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_secs())
}

fn read_file(file: &Path, warnings: &mut Vec<&'static str>) -> Result<Contents, Error> {
    Ok(match read_with_backup(file, Contents::parse)? {
        Stored::Missing => Contents::default(),
        Stored::Main(contents) | Stored::Backup(contents) => {
            if contents.format_version > FORMAT_VERSION {
                warnings.push(NEWER_FILE);
            }
            contents
        }
        Stored::Damaged(err) => {
            tracing::warn!(
                error = &err as &dyn std::error::Error,
                "starting without accounts"
            );
            // With only a damaged `.bak` left, an earlier start has moved the file already.
            if file.exists() {
                rename_retry(file, &file.with_extension("toml.broken"))?;
                warnings.push(BROKEN_FILE);
            }
            Contents::default()
        }
    })
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The password store and the file block, and the store may ask the player for a password.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    let done = tokio::task::spawn_blocking(work).await;
    done.unwrap_or_else(|err| Err(stopped(err)))
}

fn stopped(err: tokio::task::JoinError) -> Error {
    let context = "the work on the accounts stopped unexpectedly";
    Error::new(ErrorKind::Other, context).with_source(err)
}
