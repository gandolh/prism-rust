//! Who a player's name belongs to: what Mojang says, remembered for a month, or the id a server that
//! checks no accounts gives the name.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use reqwest::{Method, StatusCode};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use uuid::Uuid;

use super::model::check_player_name;
use super::store::blocking;
use crate::error::{Error, ErrorKind};
use crate::fs::{Stored, read_with_backup, write_atomic};
use crate::launch::offline::offline_uuid;
use crate::net::client::{Client, Refusal, network_failure, success, try_send};
use crate::paths::DataPaths;

const FILE: &str = "profiles.json";
/// In seconds. A player can take another name after 30 days.
const KEPT: u64 = 30 * 24 * 60 * 60;
const NO_ANSWER: &str = "Can't look the name up right now. Try again in a minute, or start the \
    server and add the player from its console.";

/// A player as a server's files name one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub uuid: Uuid,
    /// As its owner writes it.
    pub name: String,
}

impl Profile {
    /// For a server that checks no accounts.
    pub fn offline(name: &str) -> Self {
        Self {
            uuid: offline_uuid(name),
            name: name.to_owned(),
        }
    }
}

/// By name in small letters.
type Book = BTreeMap<String, Known>;

/// A profile as the cache has it.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Known {
    uuid: String,
    name: String,
    /// In seconds since 1970.
    looked_up: u64,
}

impl Known {
    /// Told in both directions, since the computer's clock may have been ahead.
    fn is_fresh(&self) -> bool {
        now().abs_diff(self.looked_up) <= KEPT
    }
}

/// Mojang's answers about names, in memory and in `cache/profiles.json`. Its clones share them.
#[derive(Debug, Clone)]
pub struct Profiles {
    file: PathBuf,
    /// `None` until the file is read.
    book: Arc<Mutex<Option<Book>>>,
}

impl Profiles {
    pub fn new(paths: &DataPaths) -> Self {
        Self {
            file: paths.cache.join(FILE),
            book: Arc::default(),
        }
    }

    /// Whose name this is, whatever its capitals.
    pub async fn lookup(&self, name: &str, client: &Client) -> Result<Profile, Error> {
        check_player_name(name)?;
        let key = name.to_ascii_lowercase();
        if let Some(known) = self.remembered(&key).await {
            return Ok(known);
        }
        let found = ask(name, client).await?;
        self.remember(key, &found).await;
        Ok(found)
    }

    async fn remembered(&self, key: &str) -> Option<Profile> {
        let mut book = self.book.lock().await;
        if book.is_none() {
            let file = self.file.clone();
            *book = Some(blocking(move || Ok(read(&file))).await.unwrap_or_default());
        }
        let known = book.as_ref()?.get(key).filter(|known| known.is_fresh())?;
        Some(Profile {
            uuid: Uuid::try_parse(&known.uuid).ok()?,
            name: known.name.clone(),
        })
    }

    /// A cache that can't be written costs a request the next time, and no more.
    async fn remember(&self, key: String, found: &Profile) {
        let known = Known {
            uuid: found.uuid.to_string(),
            name: found.name.clone(),
            looked_up: now(),
        };
        let mut book = self.book.lock().await;
        let book = book.get_or_insert_default();
        book.retain(|_, known| known.is_fresh());
        book.insert(key, known);
        let (file, book) = (self.file.clone(), book.clone());
        if let Err(err) = blocking(move || write(&file, &book)).await {
            let error = &err as &dyn std::error::Error;
            tracing::warn!(error, "a player's name is looked up again next time");
        }
    }
}

fn read(file: &Path) -> Book {
    let stored = read_with_backup(file, |bytes| serde_json::from_slice(bytes));
    match stored {
        Ok(Stored::Main(book) | Stored::Backup(book)) => book,
        Ok(Stored::Missing) => Book::new(),
        Ok(Stored::Damaged(err)) | Err(err) => {
            let error = &err as &dyn std::error::Error;
            tracing::warn!(error, "the names looked up before are lost");
            Book::new()
        }
    }
}

fn write(file: &Path, book: &Book) -> Result<(), Error> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder).map_err(|err| Error::io(folder, err))?;
    }
    let bytes = serde_json::to_vec_pretty(book)
        .map_err(|err| Error::new(ErrorKind::Other, FILE).with_source(err))?;
    write_atomic(file, &bytes)
}

/// Mojang's answer.
#[derive(Deserialize)]
struct Answer {
    /// Without its hyphens.
    id: String,
    name: String,
}

/// One try, since somebody waits for the answer.
async fn ask(name: &str, client: &Client) -> Result<Profile, Error> {
    let path = format!("minecraft/profile/lookup/name/{name}");
    let url = client.endpoints().minecraft_services.join(&path);
    let url = url.map_err(|err| Error::new(ErrorKind::Other, &*path).with_source(err))?;
    let request = client.request(Method::GET, &url)?;
    let answered = async {
        let response = try_send(request).await?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let body = success(response)?.bytes().await;
        Ok(Some(body.map_err(network_failure)?))
    };
    let body = match answered.await {
        Ok(Some(body)) => body,
        Ok(None) => {
            let words = format!("No player named {name} exists.");
            return Err(Error::new(ErrorKind::Invalid, words));
        }
        Err(Refusal::Again { error, .. } | Refusal::Final(error)) => return Err(no_answer(error)),
    };
    let answer: Answer = serde_json::from_slice(&body).map_err(no_answer)?;
    Ok(Profile {
        uuid: Uuid::try_parse(&answer.id).map_err(no_answer)?,
        name: answer.name,
    })
}

fn no_answer(why: impl std::error::Error + Send + Sync + 'static) -> Error {
    Error::new(ErrorKind::Invalid, NO_ANSWER).with_source(why)
}

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap_or_default().as_secs()
}

#[cfg(test)]
mod tests;
