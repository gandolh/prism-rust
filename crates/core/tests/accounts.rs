//! The account list with a password store that is only memory, and the sign-in services' stand-in.
#![cfg(test)]

use std::collections::BTreeMap;
use std::fs;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, SystemTime};

use prism_rust_core::auth::accounts::{
    Account, AccountKind, AccountList, LoadedAccounts, OfflinePolicy, Ready, Session,
};
use prism_rust_core::auth::chain::{Profile, SignedIn};
use prism_rust_core::auth::fake::{CLIENT_ID, Call, FakeServices, PLAYER_NAME, Trouble};
use prism_rust_core::auth::secret_store::{SecretStore, StoreError, StoreErrorKind};
use prism_rust_core::auth::{ChainConfig, Secret};
use prism_rust_core::build_info::user_agent;
use prism_rust_core::endpoints::Endpoints;
use prism_rust_core::error::{Error, ErrorKind};
use prism_rust_core::launch::{LaunchProfile, PlayRequest, Source, play, play_with_accounts};
use prism_rust_core::net::client::{Client, ClientOptions};
use prism_rust_core::paths::DataPaths;
use tokio::runtime::Handle;
use tokio::sync::oneshot;
use uuid::Uuid;

const NO_KEYRING: &str = "This computer has no password store, so Prism Rust can't remember your \
    sign-in. You'll sign in again next time you open it.";
const WRITE_FAILED: &str = "Couldn't save your sign-in in the system's password store. You'll sign \
    in again next time you open it.";
const STORE_FULL: &str = "Windows' password store is full, so your sign-in can't be saved. You'll \
    sign in again next time you open Prism Rust. To fix it, open Credential Manager, then Windows \
    Credentials, and remove entries you no longer use.";
const DELETE_FAILED: &str = "Couldn't delete your sign-in from the system's password store. Unlock \
    it, then try again.";
const SIGN_IN_LEFT: &str = "The account is removed, but its saved sign-in couldn't be deleted: no \
    password store answers on this computer now. If yours comes back, delete the PrismRust entries \
    in it.";
const NOT_SAVED: &str = "Couldn't save the list of accounts, so a change to yours may be lost when \
    Prism Rust closes. Check that the disk has space and that Prism Rust may write to its data \
    folder.";
const NEWER_FILE: &str =
    "accounts.toml was saved by a newer Prism Rust; changes to your accounts won't be saved.";
const OFFLINE_MODE: &str = "Couldn't reach Microsoft, so the game starts in offline mode. \
    Singleplayer works; online servers will refuse you.";
const EXPIRED: &str = "Your sign-in for FakeSteve has expired. Sign in again in Accounts.";
const NO_ACCOUNT: &str = "Add your Microsoft account in Accounts to play.";
const OFFLINE_LOCKED: &str = "Offline profiles need a Microsoft account that owns Minecraft.";
const NOT_OWNED: &str = "This Microsoft account doesn't own Minecraft: Java Edition. Sign in with \
    the account that bought it.";
/// The stand-in's player.
const PLAYER: Uuid = Uuid::from_u128(0xfa4e57e5_e000_4000_8000_00c0ffee0013);
const HOUR: Duration = Duration::from_secs(3600);

/// The system's password store, for one test. A clone is the same store.
#[derive(Clone, Default)]
struct Store {
    secrets: Arc<Mutex<BTreeMap<String, String>>>,
    /// How many more writes go through, and how the ones after them fail.
    refusal: Arc<Mutex<Option<(usize, StoreErrorKind)>>>,
    /// How every delete fails.
    stuck: Arc<Mutex<Option<StoreErrorKind>>>,
    held_read: Arc<Mutex<Option<HeldRead>>>,
}

/// Says that a read has begun, and waits for the test before it answers.
struct HeldRead {
    begun: oneshot::Sender<()>,
    go_on: mpsc::Receiver<()>,
}

impl Store {
    fn refuse_after(&self, writes: usize, kind: StoreErrorKind) {
        *self.refusal.lock().unwrap() = Some((writes, kind));
    }

    fn refuse_deletes(&self, kind: StoreErrorKind) {
        *self.stuck.lock().unwrap() = Some(kind);
    }

    fn repair(&self) {
        *self.refusal.lock().unwrap() = None;
        *self.stuck.lock().unwrap() = None;
    }

    /// The next read begins, and answers when the sender is used.
    fn hold_next_read(&self) -> (oneshot::Receiver<()>, mpsc::Sender<()>) {
        let (begun, has_begun) = oneshot::channel();
        let (sender, go_on) = mpsc::channel();
        *self.held_read.lock().unwrap() = Some(HeldRead { begun, go_on });
        (has_begun, sender)
    }

    /// Every entry's key, and how long it is.
    fn lengths(&self) -> Vec<(String, usize)> {
        let secrets = self.secrets.lock().unwrap();
        let length = |(key, secret): (&String, &String)| (key.clone(), secret.len());
        secrets.iter().map(length).collect()
    }

    /// The only entry, without the count in front of it.
    fn token(&self) -> String {
        let secrets = self.secrets.lock().unwrap();
        assert_eq!(secrets.len(), 1);
        let entry = secrets.values().next().unwrap();
        entry.strip_prefix("1\n").unwrap_or(entry).to_owned()
    }
}

impl SecretStore for Store {
    fn get(&self, key: &str) -> Result<Option<Secret>, StoreError> {
        let held = self.held_read.lock().unwrap().take();
        if let Some(HeldRead { begun, go_on }) = held {
            begun.send(()).unwrap();
            go_on.recv().unwrap();
        }
        let secrets = self.secrets.lock().unwrap();
        Ok(secrets.get(key).map(Secret::new))
    }

    fn set(&self, key: &str, secret: &Secret) -> Result<(), StoreError> {
        if let Some((writes, kind)) = &mut *self.refusal.lock().unwrap() {
            if *writes == 0 {
                return Err(StoreError::new(*kind, "refused"));
            }
            *writes -= 1;
        }
        let secret = secret.expose().to_owned();
        self.secrets.lock().unwrap().insert(key.to_owned(), secret);
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<bool, StoreError> {
        if let Some(kind) = *self.stuck.lock().unwrap() {
            return Err(StoreError::new(kind, "stuck"));
        }
        Ok(self.secrets.lock().unwrap().remove(key).is_some())
    }
}

/// A computer: its data folder, its password store and the services it reaches.
struct Computer {
    folder: tempfile::TempDir,
    store: Store,
    fake: FakeServices,
}

impl Computer {
    async fn new() -> Self {
        Self {
            folder: tempfile::tempdir().unwrap(),
            store: Store::default(),
            fake: FakeServices::start().await,
        }
    }

    fn paths(&self) -> DataPaths {
        let paths = DataPaths::current(Some(self.folder.path().to_owned())).unwrap();
        paths.ensure().unwrap();
        paths
    }

    fn file(&self) -> String {
        fs::read_to_string(self.folder.path().join("accounts.toml")).unwrap()
    }

    async fn load(&self, config: ChainConfig, policy: OfflinePolicy) -> LoadedAccounts {
        let loaded = AccountList::load(&self.paths(), config, policy, self.store.clone()).await;
        loaded.unwrap()
    }

    /// A release build's list, as after every start.
    async fn accounts(&self) -> AccountList {
        let policy = OfflinePolicy::NeedsOwnedAccount;
        let loaded = self.load(self.fake.config(), policy).await;
        assert_eq!(loaded.warnings, [""; 0]);
        loaded.accounts
    }

    /// After a restart, with a store that works again.
    async fn accounts_after_repair(&self) -> AccountList {
        self.store.repair();
        self.accounts().await
    }

    /// After a restart, with a store that takes nothing. Answers with what the player hears, too.
    async fn accounts_without_store(&self, kind: StoreErrorKind) -> (AccountList, &'static str) {
        self.store.refuse_after(0, kind);
        let policy = OfflinePolicy::NeedsOwnedAccount;
        let loaded = self.load(self.fake.config(), policy).await;
        assert_eq!(loaded.warnings.len(), 1);
        (loaded.accounts, loaded.warnings[0])
    }

    /// Nothing can be written to the data folder meanwhile.
    async fn without_data_folder<T>(&self, work: impl Future<Output = T>) -> T {
        let elsewhere = tempfile::tempdir().unwrap();
        let aside = elsewhere.path().join("data");
        fs::rename(self.folder.path(), &aside).unwrap();
        let result = work.await;
        fs::rename(&aside, self.folder.path()).unwrap();
        result
    }

    /// As if the file hadn't been written since the first account had this many parts.
    fn write_count(&self, parts: i64) {
        let mut table: toml::Table = self.file().parse().unwrap();
        table["accounts"][0]["secret_parts"] = parts.into();
        fs::write(self.folder.path().join("accounts.toml"), table.to_string()).unwrap();
    }

    /// Whether Microsoft is asked with exactly this token after a restart.
    async fn signs_in_with(&self, token: &str) -> bool {
        // The stand-in takes down whatever it refuses.
        let trouble = Trouble::OAuth("temporarily_unavailable");
        self.fake.plan(Call::Token, trouble);
        let accounts = self.accounts().await;
        let id = accounts.active().unwrap().id;
        accounts.sign_in(&id).await.is_ok() && self.fake.secrets().iter().any(|it| it == token)
    }

    /// The stand-in's player, whose Minecraft token is good for this long.
    fn signed_in(&self, hours_left: u64) -> SignedIn {
        SignedIn {
            profile: Profile {
                uuid: PLAYER,
                name: PLAYER_NAME.to_owned(),
            },
            minecraft_token: Secret::new("the-first-minecraft-token"),
            expires_at: SystemTime::now() + HOUR * u32::try_from(hours_left).unwrap(),
            refresh_token: self.fake.refresh_token(),
            client_id: Secret::new(CLIENT_ID),
        }
    }

    /// A launcher that has just started, with the account from an earlier day.
    async fn with_account(&self) -> (AccountList, String) {
        let earlier = self.accounts().await;
        let added = earlier.add_microsoft(self.signed_in(24)).await;
        (self.accounts().await, added.unwrap().account.id)
    }
}

fn with_refresh_token(signed_in: SignedIn, token: &str) -> SignedIn {
    SignedIn {
        refresh_token: Secret::new(token),
        ..signed_in
    }
}

fn somebody_else(signed_in: SignedIn) -> SignedIn {
    let profile = Profile {
        uuid: Uuid::from_u128(7),
        name: "Alex".to_owned(),
    };
    SignedIn {
        profile,
        ..signed_in
    }
}

/// Of this many characters, no two parts of which are alike.
fn long(length: usize) -> String {
    let numbers = (0..).flat_map(|number: usize| format!("{number}-").into_bytes());
    numbers.take(length).map(char::from).collect()
}

fn names(accounts: &AccountList) -> Vec<String> {
    accounts.list().into_iter().map(|it| it.name).collect()
}

fn active(accounts: &AccountList) -> Option<String> {
    accounts.active().map(|account| account.name)
}

fn needs_sign_in(account: &Account) -> bool {
    matches!(&account.kind, AccountKind::Microsoft(microsoft) if microsoft.needs_sign_in)
}

fn owns_game(account: &Account) -> bool {
    matches!(&account.kind, AccountKind::Microsoft(microsoft) if microsoft.owns_game)
}

fn online_token(ready: Ready) -> String {
    match ready.session {
        Session::Online { profile, token } => {
            assert_eq!((profile.uuid, profile.name.as_str()), (PLAYER, PLAYER_NAME));
            token.expose().to_owned()
        }
        other => panic!("{other:?}"),
    }
}

fn refused<T>(result: Result<T, Error>) -> String {
    let err = result.err().expect("this is refused");
    assert_eq!(err.kind(), ErrorKind::Invalid);
    err.sentence().to_owned()
}

// The list

#[tokio::test]
async fn the_first_account_plays_until_another_is_chosen_or_it_is_removed() {
    let computer = Computer::new().await;
    let accounts = computer.accounts().await;
    assert_eq!(refused(accounts.active_profile()), NO_ACCOUNT);

    let steve = accounts.add_microsoft(computer.signed_in(24)).await;
    let steve = steve.unwrap().account;
    let alex = somebody_else(computer.signed_in(24));
    let alex = accounts.add_microsoft(alex).await.unwrap().account;
    assert_eq!(names(&accounts), [PLAYER_NAME, "Alex"]);
    assert_eq!(active(&accounts).as_deref(), Some(PLAYER_NAME));

    accounts.set_active(&alex.id).await.unwrap();
    // After a restart too.
    let accounts = computer.accounts().await;
    let profile = LaunchProfile::Account {
        id: alex.id.clone(),
    };
    assert_eq!(accounts.active_profile().unwrap(), profile);

    let _ = accounts.remove(&alex.id).await.unwrap();
    assert_eq!(active(&accounts).as_deref(), Some(PLAYER_NAME));
    assert_eq!(computer.store.lengths()[0].0, steve.id);
    let _ = accounts.remove(&steve.id).await.unwrap();
    assert_eq!(names(&computer.accounts().await), [""; 0]);
    assert_eq!(computer.store.lengths(), []);
    let unknown = format!("There is no account with the id {}.", steve.id);
    assert_eq!(refused(accounts.remove(&steve.id).await), unknown);
    assert_eq!(refused(accounts.set_active(&steve.id).await), unknown);
}

#[tokio::test]
async fn signing_in_again_replaces_the_account_and_keeps_its_place() {
    let computer = Computer::new().await;
    let accounts = computer.accounts().await;
    let first = accounts.add_microsoft(computer.signed_in(24)).await;
    let first = first.unwrap().account;
    let alex = somebody_else(computer.signed_in(24));
    accounts.add_microsoft(alex).await.unwrap();

    let mut renamed = with_refresh_token(computer.signed_in(24), "a-newer-token");
    renamed.profile.name = "SteveTheSecond".to_owned();
    let again = accounts.add_microsoft(renamed).await.unwrap().account;
    assert_eq!(again.id, first.id);
    assert_eq!(names(&accounts), ["SteveTheSecond", "Alex"]);
    assert_eq!(active(&accounts).as_deref(), Some("SteveTheSecond"));
    let kept = computer.store.secrets.lock().unwrap()[&first.id].clone();
    assert_eq!(kept, "1\na-newer-token");
}

#[tokio::test]
async fn an_offline_profile_needs_an_account_that_owns_the_game() {
    let computer = Computer::new().await;
    let config = computer.fake.config();
    let loaded = computer.load(config, OfflinePolicy::Always).await;
    let steve = loaded.accounts.add_offline("Steve").await.unwrap();
    let again = loaded.accounts.add_offline("Steve").await.unwrap();
    assert_eq!(again, steve);
    assert_eq!(names(&loaded.accounts), ["Steve"]);
    let plays = loaded.accounts.sign_in(&steve.id).await.unwrap();
    let as_steve = Session::Offline {
        name: "Steve".to_owned(),
    };
    assert_eq!(plays.session, as_steve);

    // The same folder in a release build.
    let accounts = computer.accounts().await;
    assert!(!accounts.can_use_offline());
    assert_eq!(refused(accounts.add_offline("Alex").await), OFFLINE_LOCKED);
    assert_eq!(refused(accounts.sign_in(&steve.id).await), OFFLINE_LOCKED);

    let owner = accounts.add_microsoft(computer.signed_in(24)).await;
    let owner = owner.unwrap().account;
    assert!(accounts.can_use_offline());
    accounts.add_offline("Alex").await.unwrap();
    let plays = accounts.sign_in(&steve.id).await.unwrap();
    assert_eq!(plays.session, as_steve);

    let _ = accounts.remove(&owner.id).await.unwrap();
    assert_eq!(refused(accounts.sign_in(&steve.id).await), OFFLINE_LOCKED);
}

#[tokio::test]
async fn the_file_holds_no_secret_and_keeps_what_it_doesnt_know() {
    let computer = Computer::new().await;
    let file = computer.folder.path().join("accounts.toml");
    let before = r#"
        format_version = 1
        active = "0000000a"
        theme = "of a later version"
        [[accounts]]
        id = "0000000a"
        kind = "offline"
        name = "Steve"
        uuid = "5627dd98-e6be-3c21-b8a8-e92344183641"
        skin = "of a later version"
        [[accounts]]
        id = "0000000b"
        kind = "of a later version"
    "#;
    fs::write(&file, before).unwrap();
    let accounts = computer.accounts().await;
    assert_eq!(names(&accounts), ["Steve"]);
    accounts
        .add_microsoft(computer.signed_in(24))
        .await
        .unwrap();

    let table: toml::Table = computer.file().parse().unwrap();
    let later = Some("of a later version");
    assert_eq!(table["theme"].as_str(), later);
    let listed = table["accounts"].as_array().unwrap();
    assert_eq!(listed[0]["skin"].as_str(), later);
    assert_eq!(listed[1]["name"].as_str(), Some(PLAYER_NAME));
    // `printf <the client ID> | sha256sum`, its first 16 digits.
    assert_eq!(
        listed[1]["client_id_hash"].as_str(),
        Some("677529631c5eee3a")
    );
    assert_eq!(listed[1]["secret_parts"].as_integer(), Some(1));
    assert_eq!(listed[2]["kind"].as_str(), later);
    for secret in computer.fake.secrets() {
        assert!(!computer.file().contains(&secret), "{secret}");
    }
}

#[tokio::test]
async fn a_broken_file_is_kept_aside_and_a_newer_one_is_left_alone() {
    let computer = Computer::new().await;
    let file = computer.folder.path().join("accounts.toml");
    let load = || computer.load(computer.fake.config(), OfflinePolicy::Always);

    fs::write(&file, "format_version = 2\n").unwrap();
    let newer = load().await;
    assert_eq!(newer.warnings, [NEWER_FILE]);
    let added = newer.accounts.add_offline("Steve").await;
    assert_eq!(added.unwrap_err().kind(), ErrorKind::Unsupported);
    assert_eq!(computer.file(), "format_version = 2\n");

    fs::write(&file, "=").unwrap();
    let broken = load().await;
    assert_eq!(
        broken.warnings,
        [
            "The list of accounts couldn't be read, so it starts empty. The old file was kept as \
          accounts.toml.broken."
        ]
    );
    let aside = computer.folder.path().join("accounts.toml.broken");
    assert_eq!(fs::read_to_string(aside).unwrap(), "=");
    broken.accounts.add_offline("Steve").await.unwrap();
}

// The password store

#[tokio::test]
async fn a_long_refresh_token_is_kept_in_parts_and_read_back_whole() {
    let computer = Computer::new().await;
    let accounts = computer.accounts().await;
    // The first part has two more: how many there are, and a line's end.
    for (length, parts) in [
        (999, vec![1001]),
        (1000, vec![1002]),
        (3000, vec![1002, 1000, 1000]),
        // A shorter one leaves nothing of the longer one before it.
        (1001, vec![1002, 1]),
        (2, vec![4]),
        (2999, vec![1002, 1000, 999]),
    ] {
        let signed_in = with_refresh_token(computer.signed_in(24), &long(length));
        let id = accounts.add_microsoft(signed_in).await.unwrap().account.id;
        let keys = [id.clone(), format!("{id}.1"), format!("{id}.2")];
        let expected: Vec<_> = keys.into_iter().zip(parts).collect();
        assert_eq!(computer.store.lengths(), expected);
    }

    assert!(computer.signs_in_with(&long(2999)).await);
}

#[tokio::test]
async fn a_wrong_count_in_the_file_loses_no_sign_in() {
    let computer = Computer::new().await;
    let accounts = computer.accounts().await;
    let save = async |length| {
        let signed_in = with_refresh_token(computer.signed_in(24), &long(length));
        accounts.add_microsoft(signed_in).await.unwrap();
    };
    save(2500).await;
    for count in [0, 1, 2, 4] {
        computer.write_count(count);
        assert!(computer.signs_in_with(&long(2500)).await, "{count} of 3");
    }
    // What is left of the longer one isn't read with it.
    computer.store.refuse_deletes(StoreErrorKind::Other);
    save(900).await;
    computer.store.repair();
    assert_eq!(computer.store.lengths().len(), 3);
    for count in [0, 2, 3] {
        computer.write_count(count);
        assert!(computer.signs_in_with(&long(900)).await, "{count} of 1");
    }
}

/// As the first accounts were saved.
#[tokio::test]
async fn a_sign_in_without_its_own_count_is_read_by_the_files() {
    let computer = Computer::new().await;
    let (_, id) = computer.with_account().await;
    let token = long(1500);
    let (start, rest) = token.split_at(1000);
    let mut secrets = computer.store.secrets.lock().unwrap().clone();
    secrets.insert(id.clone(), start.to_owned());
    secrets.insert(format!("{id}.1"), rest.to_owned());
    *computer.store.secrets.lock().unwrap() = secrets;
    computer.write_count(2);
    assert!(computer.signs_in_with(&token).await);
}

#[tokio::test]
async fn a_list_that_cant_be_saved_is_said_and_loses_no_sign_in() {
    let computer = Computer::new().await;
    let accounts = computer.accounts().await;
    // Refused, so the file says that the store has none.
    computer.store.refuse_after(0, StoreErrorKind::Other);
    let mut signed_in = computer.signed_in(1);
    signed_in.profile.name = "SteveTheFirst".to_owned();
    let added = accounts.add_microsoft(signed_in).await.unwrap();
    let id = added.account.id;
    computer.store.repair();

    let ready = computer.without_data_folder(accounts.sign_in(&id)).await;
    let ready = ready.unwrap();
    assert_eq!(ready.warnings, [NOT_SAVED]);
    online_token(ready);

    let accounts = computer.accounts().await;
    assert!(!needs_sign_in(&accounts.active().unwrap()));
    let ready = accounts.sign_in(&id).await.unwrap();
    assert_eq!(ready.warnings, [""; 0]);
    online_token(ready);

    let newer = computer
        .file()
        .replace("format_version = 1", "format_version = 2")
        .replace(PLAYER_NAME, "SteveTheSecond");
    fs::write(computer.folder.path().join("accounts.toml"), newer).unwrap();
    let policy = OfflinePolicy::NeedsOwnedAccount;
    let accounts = computer.load(computer.fake.config(), policy).await.accounts;
    let ready = accounts.sign_in(&id).await.unwrap();
    assert_eq!(ready.warnings, [NEWER_FILE]);
}

#[tokio::test]
async fn an_account_removed_after_a_failed_start_leaves_no_sign_in_in_the_store() {
    let computer = Computer::new().await;
    let accounts = computer.accounts().await;
    let signed_in = with_refresh_token(computer.signed_in(24), &long(2500));
    let id = accounts.add_microsoft(signed_in).await.unwrap().account.id;

    computer.store.refuse_deletes(StoreErrorKind::Other);
    let (accounts, _) = computer.accounts_without_store(StoreErrorKind::Other).await;
    assert_eq!(refused(accounts.remove(&id).await), DELETE_FAILED);
    assert_eq!(names(&accounts), [PLAYER_NAME]);
    assert!(computer.file().contains(&id));

    // A full store still lets go of what it has.
    computer.store.repair();
    let (accounts, _) = computer.accounts_without_store(StoreErrorKind::Full).await;
    assert_eq!(accounts.remove(&id).await.unwrap().warning, None);
    assert_eq!(computer.store.lengths(), []);
    assert_eq!(names(&computer.accounts_after_repair().await), [""; 0]);
}

#[tokio::test]
async fn an_account_goes_without_a_store_and_the_player_hears_what_stays() {
    let computer = Computer::new().await;
    let (_, id) = computer.with_account().await;
    let missing = StoreErrorKind::Missing;
    computer.store.refuse_deletes(missing);
    let (accounts, heard) = computer.accounts_without_store(missing).await;
    assert_eq!(heard, NO_KEYRING);
    let removed = accounts.remove(&id).await.unwrap();
    assert_eq!(removed.warning, Some(SIGN_IN_LEFT));
    assert_eq!(names(&accounts), [""; 0]);
    assert!(!computer.file().contains(&id));

    // Nothing of this one was ever in a store.
    let added = accounts.add_microsoft(computer.signed_in(24)).await;
    let id = added.unwrap().account.id;
    assert_eq!(accounts.remove(&id).await.unwrap().warning, None);
}

/// What the store still has is written down until it is gone, or nobody would know that it stays.
#[tokio::test]
async fn an_old_sign_in_that_stays_in_the_store_is_still_known() {
    let computer = Computer::new().await;
    // Removes the account after a restart: at first the store won't let go of its sign-in.
    let remove = async |id: &str| {
        computer.store.refuse_deletes(StoreErrorKind::Other);
        let (accounts, _) = computer.accounts_without_store(StoreErrorKind::Full).await;
        assert_eq!(refused(accounts.remove(id).await), DELETE_FAILED);
        computer.store.repair();
        assert_eq!(accounts.remove(id).await.unwrap().warning, None);
        assert_eq!(computer.store.lengths(), []);
    };

    // Signed in again on a start without the store.
    let (_, id) = computer.with_account().await;
    let (accounts, _) = computer.accounts_without_store(StoreErrorKind::Full).await;
    let again = accounts.add_microsoft(computer.signed_in(24)).await;
    assert_eq!(again.unwrap().account.id, id);
    remove(&id).await;

    // Expired, and the store wouldn't delete it.
    let (accounts, id) = computer.with_account().await;
    computer.store.refuse_deletes(StoreErrorKind::Other);
    let trouble = Trouble::OAuth("invalid_grant");
    computer.fake.plan(Call::Token, trouble);
    assert_eq!(refused(accounts.sign_in(&id).await), EXPIRED);
    remove(&id).await;
}

#[tokio::test]
async fn without_a_password_store_a_sign_in_lasts_until_the_launcher_closes() {
    let computer = Computer::new().await;
    for (kind, words) in [
        (StoreErrorKind::Other, NO_KEYRING),
        (StoreErrorKind::Full, STORE_FULL),
    ] {
        computer.store.refuse_after(0, kind);
        let policy = OfflinePolicy::NeedsOwnedAccount;
        let load = || computer.load(computer.fake.config(), policy);
        let LoadedAccounts { accounts, warnings } = load().await;
        assert_eq!(warnings, [words]);
        assert!(!accounts.keyring_available());

        let added = accounts.add_microsoft(computer.signed_in(1)).await.unwrap();
        assert_eq!(added.warning, None, "said when the list was loaded");
        assert!(!needs_sign_in(&added.account));
        // With a refresh, so the token was somewhere.
        online_token(accounts.sign_in(&added.account.id).await.unwrap());

        let accounts = load().await.accounts;
        assert!(needs_sign_in(&accounts.active().unwrap()));
        let again = accounts.sign_in(&added.account.id).await;
        assert_eq!(refused(again), EXPIRED);
        assert_eq!(computer.store.lengths(), []);
    }
}

#[tokio::test]
async fn a_sign_in_that_cant_be_saved_says_so_and_plays() {
    for (kind, words) in [
        (StoreErrorKind::Other, WRITE_FAILED),
        (StoreErrorKind::Full, STORE_FULL),
    ] {
        let computer = Computer::new().await;
        let accounts = computer.accounts().await;
        assert!(accounts.keyring_available());
        computer.store.refuse_after(0, kind);
        let added = accounts.add_microsoft(computer.signed_in(1)).await.unwrap();
        assert_eq!(added.warning, Some(words));

        let ready = accounts.sign_in(&added.account.id).await.unwrap();
        // The new token couldn't be saved either.
        assert_eq!(ready.warnings, [words]);
        online_token(ready);
        let restarted = computer.accounts_after_repair().await;
        assert!(needs_sign_in(&restarted.active().unwrap()));
    }
}

/// The parts of two tokens together are no token.
#[tokio::test]
async fn a_token_written_by_half_is_taken_away() {
    let computer = Computer::new().await;
    let accounts = computer.accounts().await;
    let long = "x".repeat(2500);
    let signed_in = with_refresh_token(computer.signed_in(24), &long);
    accounts.add_microsoft(signed_in.clone()).await.unwrap();
    assert_eq!(computer.store.lengths().len(), 3);

    // Refused at once, the one before is still whole.
    computer.store.refuse_after(0, StoreErrorKind::Other);
    accounts.add_microsoft(signed_in.clone()).await.unwrap();
    assert_eq!(computer.store.lengths().len(), 3);
    let restarted = computer.accounts_after_repair().await;
    assert!(!needs_sign_in(&restarted.active().unwrap()));

    computer.store.refuse_after(1, StoreErrorKind::Other);
    let added = accounts.add_microsoft(signed_in).await.unwrap();
    assert_eq!(added.warning, Some(WRITE_FAILED));
    assert_eq!(computer.store.lengths(), []);
    let restarted = computer.accounts_after_repair().await;
    assert!(needs_sign_in(&restarted.active().unwrap()));
}

// Before a start

#[tokio::test]
async fn a_token_with_12_hours_left_plays_and_an_older_one_is_replaced() {
    let computer = Computer::new().await;
    let accounts = computer.accounts().await;
    let added = accounts.add_microsoft(computer.signed_in(13)).await;
    let id = added.unwrap().account.id;
    let token = online_token(accounts.sign_in(&id).await.unwrap());
    assert_eq!(token, "the-first-minecraft-token");
    assert_eq!(computer.fake.asked(), []);

    let before = computer.signed_in(11);
    let old = before.refresh_token.expose().to_owned();
    accounts.add_microsoft(before).await.unwrap();
    // Two starts at once are one refresh.
    let (one, two) = tokio::join!(accounts.sign_in(&id), accounts.sign_in(&id));
    let (one, two) = (one.unwrap(), two.unwrap());
    assert_eq!(one, two);
    let token = online_token(one);
    assert!(token.starts_with("fake-minecraft-"), "{token}");
    let refreshes = |fake: &FakeServices| {
        let asked = fake.asked();
        asked.iter().filter(|call| **call == Call::Token).count()
    };
    assert_eq!(refreshes(&computer.fake), 1);
    assert_ne!(computer.store.token(), old);

    // The saved one is Microsoft's newest, and signs in after a restart.
    let accounts = computer.accounts().await;
    online_token(accounts.sign_in(&id).await.unwrap());
    assert_eq!(refreshes(&computer.fake), 2);
}

#[tokio::test]
async fn another_builds_sign_in_has_to_be_done_again_there_alone() {
    let computer = Computer::new().await;
    let (_, id) = computer.with_account().await;
    let config = |client_id| {
        let endpoints = Endpoints::mock(&computer.fake.url()).unwrap();
        ChainConfig::new(client_id, endpoints)
    };
    let policy = OfflinePolicy::NeedsOwnedAccount;
    let accounts = computer.load(config(Some("another-id")), policy).await;
    let accounts = accounts.accounts;
    assert!(needs_sign_in(&accounts.active().unwrap()));
    assert_eq!(refused(accounts.sign_in(&id).await), EXPIRED);

    // A build that can't sign anybody in doesn't ask for it.
    let accounts = computer.load(config(None), policy).await.accounts;
    let err = accounts.sign_in(&id).await.unwrap_err();
    assert_eq!(err.sentence(), "Sign-in isn't available in this build.");

    assert_eq!(computer.fake.asked(), []);
    let accounts = computer.accounts().await;
    assert!(!needs_sign_in(&accounts.active().unwrap()));
    online_token(accounts.sign_in(&id).await.unwrap());
}

#[tokio::test]
async fn an_owner_plays_offline_while_microsoft_cant_be_reached() {
    let computer = Computer::new().await;
    let (accounts, id) = computer.with_account().await;
    // Bound and not listening, so nobody else gets the port.
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let nowhere = format!("http://{}", port.local_addr().unwrap());
    drop(port);
    let config = ChainConfig::new(Some(CLIENT_ID), Endpoints::mock(&nowhere).unwrap());
    let policy = OfflinePolicy::NeedsOwnedAccount;
    let no_network = computer.load(config.clone(), policy).await.accounts;
    computer.fake.plan(Call::Token, Trouble::Status(503));
    for accounts in [&accounts, &no_network] {
        let ready = accounts.sign_in(&id).await.unwrap();
        assert_eq!(ready.warnings, [OFFLINE_MODE]);
        let profile = Profile {
            uuid: PLAYER,
            name: PLAYER_NAME.to_owned(),
        };
        assert_eq!(ready.session, Session::OfflineMode { profile });
    }

    // Once the services said that the account doesn't own the game, it doesn't.
    computer.fake.plan(Call::Entitlements, Trouble::Owns(&[]));
    assert_eq!(refused(accounts.sign_in(&id).await), NOT_OWNED);
    assert!(!accounts.can_use_offline());
    let no_network = computer.load(config, policy).await.accounts;
    assert!(!owns_game(&no_network.active().unwrap()));
    let err = no_network.sign_in(&id).await.unwrap_err();
    assert_eq!(err.kind(), ErrorKind::Offline);
    // Bought since.
    online_token(accounts.sign_in(&id).await.unwrap());
    assert!(owns_game(&computer.accounts().await.active().unwrap()));
}

#[tokio::test]
async fn an_expired_sign_in_is_deleted_and_asked_for_again() {
    let computer = Computer::new().await;
    let (accounts, id) = computer.with_account().await;
    computer
        .fake
        .plan(Call::Token, Trouble::OAuth("invalid_grant"));
    assert_eq!(refused(accounts.sign_in(&id).await), EXPIRED);
    assert_eq!(computer.store.lengths(), []);
    // Still an owner, so offline profiles stay.
    assert!(accounts.can_use_offline());

    for accounts in [accounts, computer.accounts().await] {
        assert!(needs_sign_in(&accounts.active().unwrap()));
        assert_eq!(refused(accounts.sign_in(&id).await), EXPIRED);
    }
    assert_eq!(computer.fake.asked(), [Call::Token]);
}

#[tokio::test]
async fn a_new_refresh_token_is_saved_even_when_xbox_refuses() {
    let computer = Computer::new().await;
    let (accounts, id) = computer.with_account().await;
    let old = computer.store.token();
    computer.fake.plan(Call::Xsts, Trouble::XErr(2148916227));
    let err = accounts.sign_in(&id).await.unwrap_err();
    let details = std::error::Error::source(&err).unwrap().to_string();
    assert!(details.ends_with("(Xbox error 2148916227)"), "{details}");
    let new = computer.store.token();
    assert_ne!(new, old);
    assert!(computer.fake.secrets().contains(&new));
    assert!(!needs_sign_in(&accounts.active().unwrap()));
}

#[tokio::test]
async fn an_account_removed_during_a_refresh_leaves_nothing_behind() {
    let computer = Computer::new().await;
    let (accounts, id) = computer.with_account().await;
    let (begun, go_on) = computer.store.hold_next_read();
    let remove = async {
        begun.await.unwrap();
        let _ = accounts.remove(&id).await.unwrap();
        // What the read had in its hands already.
        let token = computer.fake.refresh_token().expose().to_owned();
        let mut secrets = computer.store.secrets.lock().unwrap();
        secrets.insert(id.clone(), token.clone());
        go_on.send(()).unwrap();
        token
    };
    let (signed_in, held) = tokio::join!(accounts.sign_in(&id), remove);
    let unknown = format!("There is no account with the id {id}.");
    assert_eq!(refused(signed_in), unknown);
    // The refresh gave a new token, and only the one this test put there is left.
    assert!(computer.fake.asked().contains(&Call::Profile));
    assert_eq!(computer.store.token(), held);
    assert_eq!(names(&accounts), [""; 0]);
}

#[tokio::test]
async fn a_start_that_is_cancelled_still_saves_the_new_refresh_token() {
    let computer = Computer::new().await;
    let (accounts, id) = computer.with_account().await;
    let old = computer.store.token();
    let nowhere = Endpoints::mock("http://127.0.0.1:9").unwrap();
    let client = Client::new(nowhere, &user_agent(None), ClientOptions::default()).unwrap();
    let request = PlayRequest {
        source: Source::Version("26.9".to_owned()),
        game_dir: computer.folder.path().join("game"),
        profile: LaunchProfile::Account { id },
        memory_mb: None,
        join: None,
    };
    let (begun, go_on) = computer.store.hold_next_read();
    let job = play_with_accounts(
        request,
        &accounts,
        &computer.paths(),
        &client,
        &Handle::current(),
    );
    begun.await.unwrap();
    job.cancel.cancel();
    assert_eq!(job.wait().await.unwrap_err().kind(), ErrorKind::Cancelled);
    assert_eq!(computer.fake.asked(), []);
    go_on.send(()).unwrap();
    let saved = async {
        while computer.store.token() == old {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let saved = tokio::time::timeout(Duration::from_secs(20), saved).await;
    saved.expect("the refresh went on by itself");
}

#[tokio::test]
async fn a_player_who_cant_play_costs_no_download() {
    let computer = Computer::new().await;
    let nowhere = Endpoints::mock("http://127.0.0.1:9").unwrap();
    let client = Client::new(nowhere, &user_agent(None), ClientOptions::default()).unwrap();
    let request = |profile| PlayRequest {
        source: Source::Version("26.9".to_owned()),
        game_dir: computer.folder.path().join("game"),
        profile,
        memory_mb: None,
        join: None,
    };
    let steve = LaunchProfile::Offline {
        name: "Steve".to_owned(),
    };
    let accounts = computer.accounts().await;
    let (paths, handle) = (computer.paths(), Handle::current());
    let job = play_with_accounts(request(steve), &accounts, &paths, &client, &handle);
    assert_eq!(refused(job.wait().await), OFFLINE_LOCKED);
    let id = "1a2b3c4d".to_owned();
    let nobody = LaunchProfile::Account { id };
    let job = play(request(nobody), &paths, &client, &handle);
    assert_eq!(refused(job.wait().await), NO_ACCOUNT);
}
