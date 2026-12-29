//! The servers on disk, one folder each: `servers/<id>/`, with `server.toml` beside the server's own
//! files.

use std::fs;
use std::io;
use std::path::{Component as PathPart, Path, PathBuf};
use std::sync::Arc;

use tokio::sync::Mutex;
use uuid::Uuid;

use super::model::{FILE, Parsed, Server};
use super::process::is_running;
use super::properties::{self, Properties};
use crate::error::{Error, ErrorKind};
use crate::fs::{Stored, read_with_backup, remove_retry, rename_retry, write_atomic};
use crate::paths::DataPaths;

/// A server on its way: it gets its own folder's name once it is whole.
const NEW: &str = ".new";

/// What a folder in `servers/` holds.
#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    Ready(Server),
    /// It can be opened or deleted, and nothing else.
    Unusable {
        id: String,
        why: Unusable,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unusable {
    /// Neither the file nor its `.bak` parses.
    Damaged,
    NewerVersion,
    /// The system didn't let us read it, for this reason. The file itself may be fine.
    Unreadable(ErrorKind),
}

impl Unusable {
    /// The one copy of these words, for the app and the dev CLI.
    pub fn sentence(self) -> &'static str {
        match self {
            Self::Damaged => "This server's settings file is damaged.",
            Self::NewerVersion => "A newer version of Prism Rust made this server.",
            Self::Unreadable(kind) => kind.sentence(),
        }
    }
}

/// Everything that reads or writes servers goes through one of these or its clones, which let one
/// change happen at a time.
#[derive(Debug, Clone)]
pub struct ServerStore {
    folder: PathBuf,
    turn: Arc<Mutex<()>>,
    creating: Arc<Mutex<()>>,
}

impl ServerStore {
    pub fn new(paths: &DataPaths) -> Self {
        Self {
            // Java can't read Windows' `\\?\` paths.
            folder: dunce::simplified(&paths.servers()).to_owned(),
            turn: Arc::default(),
            creating: Arc::default(),
        }
    }

    /// By name, and those that can't be used last.
    pub async fn list(&self) -> Result<Vec<Entry>, Error> {
        let folder = self.folder.clone();
        self.in_turn(move || list(&folder)).await
    }

    pub async fn get(&self, id: &str) -> Result<Server, Error> {
        let (folder, id) = (self.folder.clone(), id.to_owned());
        self.in_turn(move || get(&folder, &id)).await
    }

    /// Makes a server's folder. `fill` gets the server with its id, and the folder it can put files
    /// in, which isn't the last one yet: the server exists once `fill` is done, and when it fails
    /// nothing stays. One at a time.
    pub async fn create<W>(
        &self,
        mut server: Server,
        fill: impl FnOnce(Server, PathBuf) -> W,
    ) -> Result<Server, Error>
    where
        W: Future<Output = Result<(), Error>>,
    {
        let _creating = self.creating.lock().await;
        let new = self.folder.join(NEW);
        let (folder, staged) = (self.folder.clone(), new.clone());
        server.id = self
            .in_turn(move || {
                // What a launcher that was stopped in the middle left here.
                discard(&staged)?;
                fs::create_dir_all(&staged).map_err(|err| Error::io(&staged, err))?;
                Ok(new_id(&folder))
            })
            .await?;
        let mut made = fill(server.clone(), new.clone()).await;
        if made.is_ok() {
            let (own, staged) = (self.folder(&server.id), new.clone());
            let text = server.to_toml()?;
            let finish = move || {
                write_atomic(&staged.join(FILE), text.as_bytes())?;
                rename_retry(&staged, &own)
            };
            made = self.in_turn(finish).await;
        }
        if made.is_err()
            && let Err(err) = self.in_turn(move || discard(&new)).await
        {
            tracing::warn!("a server that couldn't be made left files: {err}");
        }
        made.map(|()| server)
    }

    /// Changes what the file says now, so nothing written since the caller read it is lost.
    pub async fn update(
        &self,
        id: &str,
        change: impl FnOnce(&mut Server) + Send + 'static,
    ) -> Result<Server, Error> {
        let (folder, id) = (self.folder.clone(), id.to_owned());
        self.in_turn(move || {
            let mut server = get(&folder, &id)?;
            change(&mut server);
            save(&folder, &server)?;
            Ok(server)
        })
        .await
    }

    /// Deletes the server with its world. Refused while it runs.
    pub async fn delete(&self, id: &str) -> Result<(), Error> {
        let (folder, id) = (self.folder.clone(), id.to_owned());
        self.in_turn(move || delete(&folder, &id)).await
    }

    /// `server.properties` as it is. Empty when there is none.
    pub async fn properties(&self, id: &str) -> Result<Properties, Error> {
        self.in_folder(id, read_properties).await
    }

    /// Changes settings of a stopped server: each a key and its value, all of them or none.
    pub async fn change_properties(
        &self,
        id: &str,
        changes: Vec<(String, String)>,
    ) -> Result<(), Error> {
        self.edit_properties(id, move |properties| {
            changes
                .iter()
                .try_for_each(|(key, value)| properties.change(key, value))
        })
        .await
    }

    /// A running server reads the file only when it starts, and writes over it.
    pub(super) async fn edit_properties(
        &self,
        id: &str,
        edit: impl FnOnce(&mut Properties) -> Result<(), Error> + Send + 'static,
    ) -> Result<(), Error> {
        let (folder, id) = (self.folder.clone(), id.to_owned());
        self.in_turn(move || {
            let mut server = get(&folder, &id)?;
            if is_running(&id) {
                let words = "Stop the server before changing its settings.";
                return Err(Error::new(ErrorKind::Invalid, words));
            }
            let own = folder.join(&id);
            let mut properties = read_properties(&own)?;
            edit(&mut properties)?;
            write_properties(&own, &properties)?;
            if let Some(port) = properties.port().filter(|port| *port != server.port) {
                server.port = port;
                save(&folder, &server)?;
            }
            Ok(())
        })
        .await
    }

    /// The server's own folder.
    pub fn folder(&self, id: &str) -> PathBuf {
        self.folder.join(id)
    }

    /// Works on a server's files, in its turn.
    pub(super) async fn in_folder<T: Send + 'static>(
        &self,
        id: &str,
        work: impl FnOnce(&Path) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, Error> {
        let (folder, id) = (self.folder.clone(), id.to_owned());
        self.in_turn(move || {
            get(&folder, &id)?;
            work(&folder.join(&id))
        })
        .await
    }

    async fn in_turn<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<T, Error> + Send + 'static,
    ) -> Result<T, Error> {
        let _turn = self.turn.lock().await;
        blocking(work).await
    }
}

/// Runs file work where it doesn't hold up anything else.
pub(super) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    let done = tokio::task::spawn_blocking(work).await;
    done.unwrap_or_else(|err| {
        let context = "the work on the servers stopped unexpectedly";
        Err(Error::new(ErrorKind::Other, context).with_source(err))
    })
}

pub(super) fn read_properties(folder: &Path) -> Result<Properties, Error> {
    let read = |bytes: &[u8]| Ok::<_, Error>(Properties::parse(bytes));
    Ok(
        match read_with_backup(&folder.join(properties::FILE), read)? {
            Stored::Main(properties) | Stored::Backup(properties) => properties,
            Stored::Missing | Stored::Damaged(_) => Properties::default(),
        },
    )
}

pub(super) fn write_properties(folder: &Path, properties: &Properties) -> Result<(), Error> {
    write_atomic(&folder.join(properties::FILE), &properties.to_bytes())
}

/// The start of a v4 UUID: short, because Windows limits a path's length.
fn new_id(folder: &Path) -> String {
    loop {
        let mut id = Uuid::new_v4().simple().to_string();
        id.truncate(8);
        if !folder.join(&id).exists() {
            return id;
        }
    }
}

fn discard(folder: &Path) -> Result<(), Error> {
    if folder.symlink_metadata().is_ok() {
        remove_retry(folder)?;
    }
    Ok(())
}

fn list(folder: &Path) -> Result<Vec<Entry>, Error> {
    let fail = |err| Error::io(folder, err);
    let found = match fs::read_dir(folder) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        found => found.map_err(fail)?,
    };
    let mut entries = Vec::new();
    for found in found {
        let found = found.map_err(fail)?;
        // A name with a dot in front is somebody's work in progress.
        if let Ok(id) = found.file_name().into_string()
            && !id.starts_with('.')
            && found.path().is_dir()
        {
            entries.extend(read(folder, &id));
        }
    }
    entries.sort_by_cached_key(|entry| match entry {
        Entry::Ready(server) => (0, server.name.to_lowercase(), server.id.clone()),
        Entry::Unusable { id, .. } => (1, id.clone(), String::new()),
    });
    Ok(entries)
}

/// `None` for a folder without the file.
fn read(folder: &Path, id: &str) -> Option<Entry> {
    let file = folder.join(id).join(FILE);
    let unusable = |why| Entry::Unusable {
        id: id.to_owned(),
        why,
    };
    let stored = read_with_backup(&file, |bytes| Server::parse(id, bytes));
    Some(match stored {
        Ok(Stored::Missing) => return None,
        Ok(Stored::Main(Parsed::Server(found)) | Stored::Backup(Parsed::Server(found))) => {
            Entry::Ready(found)
        }
        Ok(Stored::Main(Parsed::Newer) | Stored::Backup(Parsed::Newer)) => {
            unusable(Unusable::NewerVersion)
        }
        Ok(Stored::Damaged(err)) => {
            tracing::warn!(
                error = &err as &dyn std::error::Error,
                "a server is damaged"
            );
            unusable(Unusable::Damaged)
        }
        Err(err) => {
            tracing::warn!(
                error = &err as &dyn std::error::Error,
                "a server can't be read"
            );
            unusable(Unusable::Unreadable(err.kind()))
        }
    })
}

fn get(folder: &Path, id: &str) -> Result<Server, Error> {
    match read(folder, checked(id)?) {
        Some(Entry::Ready(server)) => Ok(server),
        Some(Entry::Unusable { why, .. }) => {
            Err(Error::new(ErrorKind::Unsupported, why.sentence()))
        }
        None => Err(unknown(id)),
    }
}

/// An id somebody typed must not lead out of the folder.
fn checked(id: &str) -> Result<&str, Error> {
    let mut parts = Path::new(id).components();
    let is_a_name = matches!(
        (parts.next(), parts.next()),
        (Some(PathPart::Normal(name)), None) if name == id
    );
    if is_a_name && !id.starts_with('.') {
        Ok(id)
    } else {
        Err(unknown(id))
    }
}

fn unknown(id: &str) -> Error {
    let words = format!("There is no server with the id {id}.");
    Error::new(ErrorKind::Invalid, words)
}

fn save(folder: &Path, server: &Server) -> Result<(), Error> {
    let file = folder.join(&server.id).join(FILE);
    write_atomic(&file, server.to_toml()?.as_bytes())
}

/// The file goes last, so a server of which something couldn't be deleted is still listed.
fn delete(folder: &Path, id: &str) -> Result<(), Error> {
    if read(folder, checked(id)?).is_none() {
        return Err(unknown(id));
    }
    if is_running(id) {
        let words = "Stop the server before deleting it.";
        return Err(Error::new(ErrorKind::Invalid, words));
    }
    let own = folder.join(id);
    let fail = |err| Error::io(&own, err);
    // Another folder that a link leads to is not ours to empty.
    if own.symlink_metadata().map_err(fail)?.is_dir() {
        for inside in fs::read_dir(&own).map_err(fail)? {
            let inside = inside.map_err(fail)?;
            if inside.file_name() != FILE {
                remove_retry(&inside.path())?;
            }
        }
    }
    remove_retry(&own)
}

#[cfg(test)]
mod tests;
