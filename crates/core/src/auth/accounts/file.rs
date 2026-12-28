//! `accounts.toml`: who the accounts are, and nothing that could sign one in.

use serde::Serialize;
use serde::de::DeserializeOwned;
use uuid::Uuid;

use super::{Account, AccountKind, MicrosoftAccount};
use crate::error::{Error, ErrorKind};
use crate::settings::{FileProblem, take, take_format_version};

pub(super) const FILE: &str = "accounts.toml";
pub(super) const FORMAT_VERSION: u32 = 1;

/// What the file says.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Contents {
    pub format_version: u32,
    /// Always one of `accounts`, unless there is none.
    pub active: Option<String>,
    pub accounts: Vec<Account>,
    /// Entries this version can't use, written back as they were.
    unusable: Vec<toml::Value>,
    /// Keys this version doesn't know, written back as they were. Each account has its own.
    extra: toml::Table,
}

impl Default for Contents {
    fn default() -> Self {
        Self {
            format_version: FORMAT_VERSION,
            active: None,
            accounts: Vec::new(),
            unusable: Vec::new(),
            extra: toml::Table::new(),
        }
    }
}

impl Contents {
    /// Each key is read alone, so a bad one costs no more than itself, or its account.
    pub fn parse(bytes: &[u8]) -> Result<Self, FileProblem> {
        let mut table: toml::Table = std::str::from_utf8(bytes)?.parse()?;
        let format_version = take_format_version(&mut table)?;
        let active = take(&mut table, "active", FILE);
        let listed: Vec<toml::Value> = take(&mut table, "accounts", FILE).unwrap_or_default();
        let (mut accounts, mut unusable) = (Vec::new(), Vec::new());
        for entry in listed {
            match account(&entry) {
                Some(account) => accounts.push(account),
                None => {
                    tracing::warn!("an entry in {FILE} can't be used and is left as it is");
                    unusable.push(entry);
                }
            }
        }
        let mut contents = Self {
            format_version,
            active,
            accounts,
            unusable,
            extra: table,
        };
        contents.check_active();
        Ok(contents)
    }

    /// Without its account the first one takes over: a player who has accounts always plays as one.
    pub fn check_active(&mut self) {
        let is_active = |account: &Account| Some(&account.id) == self.active.as_ref();
        if !self.accounts.iter().any(is_active) {
            self.active = self.accounts.first().map(|account| account.id.clone());
        }
    }

    pub fn to_toml(&self) -> Result<String, Error> {
        let known = self.accounts.iter().map(Account::entry).map(Entry::Known);
        let unusable = self.unusable.iter().map(Entry::Unusable);
        let file = File {
            format_version: self.format_version,
            active: self.active.as_deref(),
            extra: &self.extra,
            accounts: known.chain(unusable).collect(),
        };
        toml::to_string_pretty(&file).map_err(|err| {
            Error::new(ErrorKind::Other, "the accounts can't be written as TOML").with_source(err)
        })
    }
}

fn account(entry: &toml::Value) -> Option<Account> {
    let mut table = entry.as_table()?.clone();
    let table = &mut table;
    let text = |table: &mut toml::Table, key: &str| -> Option<String> { known(table, key) };
    let id = text(table, "id").filter(|id| !id.is_empty())?;
    let name = text(table, "name")?;
    let uuid = Uuid::try_parse(&text(table, "uuid")?).ok()?;
    let kind = match text(table, "kind")?.as_str() {
        "offline" => AccountKind::Offline,
        "microsoft" => AccountKind::Microsoft(MicrosoftAccount {
            owns_game: known(table, "owns_game").unwrap_or_default(),
            checked_at: known(table, "checked_at").unwrap_or_default(),
            client_id_hash: known(table, "client_id_hash").unwrap_or_default(),
            secret_parts: known(table, "secret_parts").unwrap_or_default(),
            needs_sign_in: false,
        }),
        _ => return None,
    };
    Some(Account {
        id,
        name,
        uuid,
        kind,
        extra: std::mem::take(table),
    })
}

fn known<T: DeserializeOwned>(table: &mut toml::Table, key: &str) -> Option<T> {
    take(table, key, FILE)
}

/// Single values first and tables last, as TOML wants them.
#[derive(Serialize)]
struct File<'a> {
    format_version: u32,
    active: Option<&'a str>,
    #[serde(flatten)]
    extra: &'a toml::Table,
    accounts: Vec<Entry<'a>>,
}

#[derive(Serialize)]
#[serde(untagged)]
enum Entry<'a> {
    Known(KnownEntry<'a>),
    Unusable(&'a toml::Value),
}

#[derive(Serialize)]
struct KnownEntry<'a> {
    id: &'a str,
    kind: &'static str,
    name: &'a str,
    uuid: String,
    #[serde(flatten)]
    microsoft: Option<MicrosoftEntry<'a>>,
    #[serde(flatten)]
    extra: &'a toml::Table,
}

#[derive(Serialize)]
struct MicrosoftEntry<'a> {
    owns_game: bool,
    checked_at: u64,
    client_id_hash: &'a str,
    secret_parts: usize,
}

impl Account {
    fn entry(&self) -> KnownEntry<'_> {
        let (kind, microsoft) = match &self.kind {
            AccountKind::Offline => ("offline", None),
            AccountKind::Microsoft(microsoft) => ("microsoft", Some(microsoft)),
        };
        KnownEntry {
            id: &self.id,
            kind,
            name: &self.name,
            uuid: self.uuid.to_string(),
            microsoft: microsoft.map(|microsoft| MicrosoftEntry {
                owns_game: microsoft.owns_game,
                checked_at: microsoft.checked_at,
                client_id_hash: &microsoft.client_id_hash,
                secret_parts: microsoft.secret_parts,
            }),
            extra: &self.extra,
        }
    }
}
