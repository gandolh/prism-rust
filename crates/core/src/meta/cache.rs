//! Metadata kept on disk, so that a computer with no network still starts what it has.

use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

use crate::error::{Error, ErrorKind};
use crate::fs::{Stored, read_with_backup, write_atomic};
use crate::net::Url;
use crate::net::client::{Client, Conditional, Instead};
use crate::net::download::Hash;

/// An ETag that no file has. Whoever has a saved copy but no ETag for it sends this one: the server
/// answers with the whole file, and [`Client::get_conditional`] tries only once, so that a computer
/// with no network gets to its copy at once.
pub(super) const NO_ETAG: &str = "\"none\"";

/// How a file's bytes become its value. Whatever isn't the expected file is an error.
pub(crate) type Parse<T> = fn(&[u8]) -> Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// A JSON file on a server, and the copy of it on disk. Beside the copy, `<name>.etag.toml` holds
/// what the server needs to say whether it is still right.
#[derive(Debug, Clone)]
pub struct CachedJson {
    file: PathBuf,
    url: Url,
}

/// The file beside a copy. The two are written one after the other, so a crash can leave a copy with
/// another copy's ETag, and the server's "not changed" would then keep the wrong one for good.
/// `sha1` says which copy this belongs to.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Validators {
    sha1: String,
    etag: Option<String>,
    last_modified: Option<String>,
}

/// A copy found on disk.
#[derive(Debug)]
pub(crate) struct Saved<T> {
    pub(crate) value: T,
    /// `None` for a `.bak`: it is an older copy, there to be used only when nothing newer comes.
    pub(super) sha1: Option<Hash>,
}

impl CachedJson {
    /// `file` belongs in the data folder; its folder is made when needed.
    pub fn new(file: impl Into<PathBuf>, url: Url) -> Self {
        Self {
            file: file.into(),
            url,
        }
    }

    /// Asks the server whether the copy is still right and downloads the file when it isn't. When
    /// that fails in any way and there is a copy, the copy is used, with a warning in the log.
    pub async fn load<T>(&self, client: &Client) -> Result<T, Error>
    where
        T: DeserializeOwned + Send + 'static,
    {
        self.load_or(client, |_, _| None).await
    }

    /// [`CachedJson::load`], where `instead` may take a refusal for a file, which is kept as one.
    pub(crate) async fn load_or<T>(&self, client: &Client, instead: Instead) -> Result<T, Error>
    where
        T: DeserializeOwned + Send + 'static,
    {
        self.load_as(client, json, instead).await
    }

    /// [`CachedJson::load_or`] for a file that isn't JSON.
    pub(crate) async fn load_as<T: Send + 'static>(
        &self,
        client: &Client,
        parse: Parse<T>,
        instead: Instead,
    ) -> Result<T, Error> {
        let (file, beside) = (self.file.clone(), self.validators_file());
        let (saved, validators) = blocking(move || {
            let saved = read_saved_as(&file, parse)?;
            let sha1 = saved.as_ref().and_then(|saved| saved.sha1);
            Ok((saved, sha1.and_then(|sha1| read_validators(&beside, sha1))))
        })
        .await?;

        let (etag, last_modified) = match &validators {
            Some(known) => (known.etag.as_deref(), known.last_modified.as_deref()),
            None => (saved.as_ref().map(|_| NO_ETAG), None),
        };
        let answer = client.get_conditional_or(&self.url, etag, last_modified, instead);
        let fetched = match answer.await {
            Ok(Conditional::Fresh {
                bytes,
                etag,
                last_modified,
            }) => self.keep(bytes, parse, etag, last_modified).await,
            Ok(Conditional::NotModified) => match saved {
                Some(saved) => return Ok(saved.value),
                None => Err(Error::new(ErrorKind::ServerDown, self.url.as_str())),
            },
            Err(err) => Err(err),
        };
        let name = self.file.file_name().unwrap_or_default();
        or_saved(fetched, saved, &name.to_string_lossy())
    }

    async fn keep<T: Send + 'static>(
        &self,
        bytes: Vec<u8>,
        parse: Parse<T>,
        etag: Option<String>,
        last_modified: Option<String>,
    ) -> Result<T, Error> {
        let (file, beside, url) = (self.file.clone(), self.validators_file(), self.url.clone());
        blocking(move || {
            // Before anything is written: a hotel's sign-in page also comes as a good answer.
            let value = parse(&bytes)
                .map_err(|err| Error::new(ErrorKind::Corrupted, url.as_str()).with_source(err))?;
            let mut files = vec![(file, bytes)];
            if etag.is_some() || last_modified.is_some() {
                let validators = Validators {
                    sha1: sha1_of(&files[0].1).to_string(),
                    etag,
                    last_modified,
                };
                let text = toml::to_string(&validators)
                    .map_err(|err| Error::new(ErrorKind::Other, url.as_str()).with_source(err))?;
                files.push((beside, text.into_bytes()));
            }
            save_or_warn(&files);
            Ok(value)
        })
        .await
    }

    fn validators_file(&self) -> PathBuf {
        let mut name = self.file.clone().into_os_string();
        name.push(".etag.toml");
        name.into()
    }
}

/// `None` when they belong to another copy than the one with this SHA-1, or can't be read.
fn read_validators(file: &Path, sha1: Hash) -> Option<Validators> {
    let text = std::fs::read_to_string(file).ok()?;
    let validators: Validators = toml::from_str(&text).ok()?;
    (validators.sha1 == sha1.to_string()).then_some(validators)
}

/// `None` when there is no copy, or none that parses.
pub(crate) fn read_saved<T: DeserializeOwned>(file: &Path) -> Result<Option<Saved<T>>, Error> {
    read_saved_as(file, json)
}

/// [`read_saved`] for a file that isn't JSON.
pub(crate) fn read_saved_as<T>(file: &Path, parse: Parse<T>) -> Result<Option<Saved<T>>, Error> {
    let with_sha1 = |bytes: &[u8]| {
        parse(bytes).map(|value| Saved {
            value,
            sha1: Some(sha1_of(bytes)),
        })
    };
    Ok(match read_with_backup(file, with_sha1)? {
        Stored::Main(saved) => Some(saved),
        Stored::Backup(saved) => Some(Saved {
            sha1: None,
            ..saved
        }),
        Stored::Missing => None,
        Stored::Damaged(err) => {
            tracing::warn!("{err}, so it is downloaded again");
            None
        }
    })
}

fn json<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, Box<dyn std::error::Error + Send + Sync>> {
    Ok(serde_json::from_slice(bytes)?)
}

/// Writes the files in order, stopping at one that fails. A full disk or a file in use costs the
/// next start a download, and this one nothing.
pub(super) fn save_or_warn(files: &[(PathBuf, Vec<u8>)]) {
    let saved = files.iter().try_for_each(|(file, bytes)| {
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder).map_err(|err| Error::io(folder, err))?;
        }
        write_atomic(file, bytes)
    });
    if let Err(err) = saved {
        let error = &err as &dyn std::error::Error;
        tracing::warn!(error, "a downloaded file can't be kept for the next start");
    }
}

/// What was fetched. When that failed and there is a copy: the copy, and a warning.
pub(super) fn or_saved<T>(
    fetched: Result<T, Error>,
    saved: Option<Saved<T>>,
    name: &str,
) -> Result<T, Error> {
    match (fetched, saved) {
        (Err(err), Some(saved)) => {
            let error = &err as &dyn std::error::Error;
            tracing::warn!(error, "using the saved copy of {name}, which may be old");
            Ok(saved.value)
        }
        (fetched, _) => fetched,
    }
}

pub(super) fn sha1_of(bytes: &[u8]) -> Hash {
    Hash::Sha1(Sha1::digest(bytes).into())
}

/// Runs file work where it doesn't hold up downloads.
pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    let done = tokio::task::spawn_blocking(work).await;
    done.unwrap_or_else(|err| {
        Err(Error::new(
            ErrorKind::Other,
            "the work on a saved file stopped unexpectedly",
        )
        .with_source(err))
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Duration;

    use tempfile::TempDir;
    use tokio::net::TcpSocket;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockGuard, MockServer, ResponseTemplate};

    use super::*;
    use crate::build_info::user_agent;
    use crate::endpoints::Endpoints;
    use crate::meta::manifest::VersionManifest;
    use crate::meta::version::Version;
    use crate::net::client::ClientOptions;
    use crate::paths::DataPaths;

    const LIST: &str = "/piston-meta.mojang.com/list.json";

    fn client(server: &str) -> Client {
        let options = ClientOptions {
            retry_delays: vec![Duration::from_millis(1); 3],
            ..ClientOptions::default()
        };
        let endpoints = Endpoints::mock(server).unwrap();
        Client::new(endpoints, &user_agent(None), options).unwrap()
    }

    /// A client that finds nobody at home. The socket keeps the port from the servers of the tests
    /// beside this one, and refuses every connection because it never listens.
    fn no_server() -> (Client, TcpSocket) {
        let socket = TcpSocket::new_v4().unwrap();
        socket.bind(([127, 0, 0, 1], 0).into()).unwrap();
        let address = socket.local_addr().unwrap();
        (client(&format!("http://{address}")), socket)
    }

    fn list_in(folder: &TempDir) -> CachedJson {
        let url = Url::parse("https://piston-meta.mojang.com/list.json").unwrap();
        CachedJson::new(folder.path().join("meta/list.json"), url)
    }

    async fn load(list: &CachedJson, client: &Client) -> Result<Vec<u32>, ErrorKind> {
        list.load(client).await.map_err(|err| err.kind())
    }

    fn read(folder: &TempDir, name: &str) -> String {
        fs::read_to_string(folder.path().join("meta").join(name)).unwrap()
    }

    /// The server as it is while the guards live: this body under this ETag, and a 304 for whoever
    /// has it already. The first mock that matches answers. `with_priority` would sort the mocks
    /// again, and a dropped guard would then switch off another one.
    async fn serve(server: &MockServer, etag: &str, body: &str) -> [MockGuard; 2] {
        let unchanged = Mock::given(path(LIST))
            .and(header("if-none-match", etag))
            .respond_with(ResponseTemplate::new(304));
        let whole = Mock::given(path(LIST)).respond_with(
            ResponseTemplate::new(200)
                .insert_header("etag", etag)
                .set_body_string(body),
        );
        [
            unchanged.mount_as_scoped(server).await,
            whole.mount_as_scoped(server).await,
        ]
    }

    #[tokio::test]
    async fn a_copy_is_kept_until_the_server_has_another() {
        let folder = tempfile::tempdir().unwrap();
        let list = list_in(&folder);
        let server = MockServer::start().await;
        let client = client(&server.uri());

        let [unchanged, whole] = serve(&server, "v1", "[1]").await;
        assert_eq!(load(&list, &client).await, Ok(vec![1]));
        assert_eq!(load(&list, &client).await, Ok(vec![1]));
        assert_eq!(whole.received_requests().await.len(), 1);
        assert_eq!(unchanged.received_requests().await.len(), 1);
        assert_eq!(read(&folder, "list.json"), "[1]");
        drop((unchanged, whole));

        let [unchanged, whole] = serve(&server, "v2", "[2]").await;
        assert_eq!(load(&list, &client).await, Ok(vec![2]));
        assert_eq!(load(&list, &client).await, Ok(vec![2]));
        assert_eq!(whole.received_requests().await.len(), 1);
        assert_eq!(unchanged.received_requests().await.len(), 1);
    }

    #[tokio::test]
    async fn when_the_server_fails_the_copy_is_used_after_one_try() {
        let folder = tempfile::tempdir().unwrap();
        let list = list_in(&folder);
        let server = MockServer::start().await;
        let client = client(&server.uri());
        drop({
            let guards = serve(&server, "v1", "[1]").await;
            load(&list, &client).await.unwrap();
            guards
        });

        for answer in [
            ResponseTemplate::new(503),
            ResponseTemplate::new(200)
                .insert_header("etag", "hotel")
                .set_body_string("<html>Welcome to our wifi</html>"),
        ] {
            let failing = Mock::given(path(LIST))
                .respond_with(answer)
                .mount_as_scoped(&server)
                .await;
            assert_eq!(load(&list, &client).await, Ok(vec![1]));
            assert_eq!(failing.received_requests().await.len(), 1);
        }
        let (offline, _port) = no_server();
        assert_eq!(load(&list, &offline).await, Ok(vec![1]));

        // None of that touched the copy or its ETag.
        let [unchanged, _whole] = serve(&server, "v1", "[1]").await;
        assert_eq!(load(&list, &client).await, Ok(vec![1]));
        assert_eq!(unchanged.received_requests().await.len(), 1);
    }

    #[tokio::test]
    async fn with_no_copy_a_failure_is_an_error_and_nothing_is_written() {
        let folder = tempfile::tempdir().unwrap();
        let list = list_in(&folder);
        let (offline, _port) = no_server();
        assert_eq!(load(&list, &offline).await, Err(ErrorKind::Offline));

        let server = MockServer::start().await;
        let client = client(&server.uri());
        let nonsense = ResponseTemplate::new(200).set_body_string("<html></html>");
        for (answer, kind) in [
            (ResponseTemplate::new(500), ErrorKind::ServerDown),
            (nonsense, ErrorKind::Corrupted),
        ] {
            let _failing = Mock::given(path(LIST))
                .respond_with(answer)
                .mount_as_scoped(&server)
                .await;
            assert_eq!(load(&list, &client).await, Err(kind));
        }
        assert!(!folder.path().join("meta").exists());
    }

    /// A folder as it is after `[1]` was loaded and then `[2]`, so both files have a `.bak`.
    async fn loaded_twice(server: &MockServer) -> TempDir {
        let folder = tempfile::tempdir().unwrap();
        let client = client(&server.uri());
        for (etag, body, number) in [("v1", "[1]", 1), ("v2", "[2]", 2)] {
            let _guards = serve(server, etag, body).await;
            assert_eq!(load(&list_in(&folder), &client).await, Ok(vec![number]));
        }
        assert_eq!(read(&folder, "list.json.bak"), "[1]");
        assert!(read(&folder, "list.json.etag.toml").contains("v2"));
        assert!(read(&folder, "list.json.etag.toml.bak").contains("v1"));
        folder
    }

    /// Loads while the server fails, which takes the best copy there is after one try, then from a
    /// server that has `body`, which has to end with that on disk and in use.
    async fn recovers(folder: &TempDir, saved: u32, etag: &str, body: &str, online: u32) {
        let list = list_in(folder);
        let server = MockServer::start().await;
        let client = client(&server.uri());
        let failing = Mock::given(path(LIST))
            .respond_with(ResponseTemplate::new(503))
            .mount_as_scoped(&server)
            .await;
        assert_eq!(load(&list, &client).await, Ok(vec![saved]));
        assert_eq!(failing.received_requests().await.len(), 1);
        drop(failing);

        let [unchanged, whole] = serve(&server, etag, body).await;
        assert_eq!(load(&list, &client).await, Ok(vec![online]));
        assert_eq!(read(folder, "list.json"), body);
        assert_eq!(whole.received_requests().await.len(), 1);
        assert_eq!(load(&list, &client).await, Ok(vec![online]));
        assert_eq!(unchanged.received_requests().await.len(), 1);
    }

    #[tokio::test]
    async fn a_crash_between_the_file_and_its_etag_never_pairs_it_with_the_old_one() {
        let server = MockServer::start().await;
        let folder = loaded_twice(&server).await;
        let meta = folder.path().join("meta");
        fs::rename(
            meta.join("list.json.etag.toml.bak"),
            meta.join("list.json.etag.toml"),
        )
        .unwrap();
        // The server went back to its first file. Asked with the old ETag it would say "not
        // changed", and `[2]` would stay.
        recovers(&folder, 2, "v1", "[1]", 1).await;

        // The same crash with the old ETag already moved away.
        let folder = loaded_twice(&server).await;
        fs::remove_file(folder.path().join("meta/list.json.etag.toml")).unwrap();
        recovers(&folder, 2, "v2", "[2]", 2).await;
    }

    #[tokio::test]
    async fn a_file_that_is_gone_or_damaged_leaves_the_bak_to_start_with() {
        let server = MockServer::start().await;
        for damage in [None, Some("[2"), Some("")] {
            let folder = loaded_twice(&server).await;
            let file = folder.path().join("meta/list.json");
            match damage {
                None => fs::remove_file(&file).unwrap(),
                Some(text) => fs::write(&file, text).unwrap(),
            }
            // `v2` is still beside it. Sent for the `.bak`, it would keep `[1]` for good.
            recovers(&folder, 1, "v2", "[2]", 2).await;
        }

        // A crash between the two renames of a write: the file has only just become the `.bak`, and
        // the ETag is its own. It has to come back under its name all the same.
        let folder = loaded_twice(&server).await;
        let file = folder.path().join("meta/list.json");
        fs::rename(&file, folder.path().join("meta/list.json.bak")).unwrap();
        recovers(&folder, 2, "v2", "[2]", 2).await;

        let folder = loaded_twice(&server).await;
        for name in ["list.json", "list.json.bak"] {
            fs::write(folder.path().join("meta").join(name), "[").unwrap();
        }
        let list = list_in(&folder);
        let (offline, _port) = no_server();
        assert_eq!(load(&list, &offline).await, Err(ErrorKind::Offline));
        let _guards = serve(&server, "v2", "[2]").await;
        assert_eq!(load(&list, &client(&server.uri())).await, Ok(vec![2]));
    }

    const ONE: &str = r#"{"id": "26.9", "mainClass": "One", "libraries": []}"#;
    const TWO: &str = r#"{"id": "26.9", "mainClass": "Two", "libraries": []}"#;
    /// From sha1sum.
    const ONE_SHA1: &str = "9da3a2989cd4edc9292fc96c0635953b4a199006";
    const TWO_SHA1: &str = "08da795b1ddacf876f231b5e29657385210717ac";

    /// Mojang's list with one version, whose file has this SHA-1, as long as the guard lives.
    async fn list_version(server: &MockServer, id: &str, sha1: &str) -> MockGuard {
        let entry = format!(
            r#"{{"id": "{id}", "type": "release", "url": "https://piston-meta.mojang.com/{sha1}.json",
                "time": "2026-12-20T00:00:00+00:00", "releaseTime": "2026-12-01T00:00:00+00:00",
                "sha1": "{sha1}"}}"#
        );
        let body = format!(
            r#"{{"latest": {{"release": "{id}", "snapshot": "{id}"}}, "versions": [{entry}]}}"#
        );
        Mock::given(path(
            "/piston-meta.mojang.com/mc/game/version_manifest_v2.json",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_string(body))
        .mount_as_scoped(server)
        .await
    }

    async fn serve_version(server: &MockServer, sha1: &str, body: &str) -> MockGuard {
        Mock::given(method("GET"))
            .and(path(format!("/piston-meta.mojang.com/{sha1}.json")))
            .respond_with(ResponseTemplate::new(200).set_body_string(body))
            .mount_as_scoped(server)
            .await
    }

    async fn main_class(id: &str, client: &Client, paths: &DataPaths) -> Result<String, ErrorKind> {
        let version = Version::load(id, client, paths).await;
        version
            .map(|version| version.main_class)
            .map_err(|err| err.kind())
    }

    #[tokio::test]
    async fn a_version_file_is_fetched_once_and_again_when_mojang_changes_it() {
        let folder = tempfile::tempdir().unwrap();
        let paths = DataPaths::current(Some(folder.path().to_owned())).unwrap();
        let file = folder.path().join("versions/26.9/26.9.json");
        let server = MockServer::start().await;
        let client = client(&server.uri());

        let listed = list_version(&server, "26.9", ONE_SHA1).await;
        let one = serve_version(&server, ONE_SHA1, ONE).await;
        for _ in 0..2 {
            let loaded = main_class("26.9", &client, &paths).await;
            assert_eq!(loaded.as_deref(), Ok("One"));
        }
        assert_eq!(one.received_requests().await.len(), 1);
        assert_eq!(fs::read_to_string(&file).unwrap(), ONE);
        drop(listed);

        // The list has the new file's SHA-1, and the file itself can't be had yet: one try, then
        // the old one.
        let _listed = list_version(&server, "26.9", TWO_SHA1).await;
        let failing = Mock::given(path(format!("/piston-meta.mojang.com/{TWO_SHA1}.json")))
            .respond_with(ResponseTemplate::new(503))
            .mount_as_scoped(&server)
            .await;
        let loaded = main_class("26.9", &client, &paths).await;
        assert_eq!(loaded.as_deref(), Ok("One"));
        assert_eq!(failing.received_requests().await.len(), 1);
        drop(failing);

        let _two = serve_version(&server, TWO_SHA1, TWO).await;
        let loaded = main_class("26.9", &client, &paths).await;
        assert_eq!(loaded.as_deref(), Ok("Two"));
        assert_eq!(fs::read_to_string(&file).unwrap(), TWO);
    }

    #[tokio::test]
    async fn a_version_on_disk_starts_with_no_network() {
        let folder = tempfile::tempdir().unwrap();
        let paths = DataPaths::current(Some(folder.path().to_owned())).unwrap();
        let server = MockServer::start().await;
        let _listed = list_version(&server, "26.9", ONE_SHA1).await;
        let _one = serve_version(&server, ONE_SHA1, ONE).await;
        let loaded = main_class("26.9", &client(&server.uri()), &paths).await;
        assert_eq!(loaded.as_deref(), Ok("One"));

        let (offline, _port) = no_server();
        let loaded = main_class("26.9", &offline, &paths).await;
        assert_eq!(loaded.as_deref(), Ok("One"));
        let loaded = main_class("26.8", &offline, &paths).await;
        assert_eq!(loaded, Err(ErrorKind::Invalid), "not in the saved list");

        // Without the list too.
        fs::remove_dir_all(paths.meta()).unwrap();
        let loaded = main_class("26.9", &offline, &paths).await;
        assert_eq!(loaded.as_deref(), Ok("One"));
        // Where `..` would lead: outside the versions folder.
        fs::write(folder.path().join("...json"), ONE).unwrap();
        for id in ["26.8", ".."] {
            let loaded = main_class(id, &offline, &paths).await;
            assert_eq!(loaded, Err(ErrorKind::Offline), "{id}");
        }
    }

    #[tokio::test]
    async fn a_version_file_with_another_sha1_is_damaged_and_not_kept() {
        let folder = tempfile::tempdir().unwrap();
        let paths = DataPaths::current(Some(folder.path().to_owned())).unwrap();
        let server = MockServer::start().await;
        let _listed = list_version(&server, "26.9", ONE_SHA1).await;
        let _wrong = serve_version(&server, ONE_SHA1, TWO).await;
        let loaded = main_class("26.9", &client(&server.uri()), &paths).await;
        assert_eq!(loaded, Err(ErrorKind::Corrupted));
        assert!(!paths.versions().exists());
    }

    #[tokio::test]
    async fn an_id_that_would_leave_the_folder_is_refused_and_left_out() {
        let folder = tempfile::tempdir().unwrap();
        let paths = DataPaths::current(Some(folder.path().to_owned())).unwrap();
        let server = MockServer::start().await;
        let client = client(&server.uri());
        let _listed = list_version(&server, "../26.9", ONE_SHA1).await;
        let _one = serve_version(&server, ONE_SHA1, ONE).await;

        let manifest = VersionManifest::load(&client, &paths).await.unwrap();
        assert_eq!(manifest.versions, []);
        let loaded = main_class("../26.9", &client, &paths).await;
        assert_eq!(loaded, Err(ErrorKind::Corrupted));
        assert!(!folder.path().join("26.9").exists());
    }
}
