use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::build_info::user_agent;
use crate::endpoints::Endpoints;
use crate::net::client::ClientOptions;

const NOTCH: &str = "069a79f4-44e9-4726-a5be-fca90e38aaf5";
const ANSWER: &str = include_str!("../../../tests/fixtures/server/profile.json");

struct Desk {
    _dir: tempfile::TempDir,
    paths: DataPaths,
    server: MockServer,
    client: Client,
}

impl Desk {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let server = MockServer::start().await;
        let endpoints = Endpoints::mock(&server.uri()).unwrap();
        Self {
            paths: DataPaths::current(Some(dir.path().to_owned())).unwrap(),
            client: Client::new(endpoints, &user_agent(None), ClientOptions::default()).unwrap(),
            _dir: dir,
            server,
        }
    }

    /// Answers for this name so many times, no more and no less.
    async fn answer(&self, name: &str, times: u64, response: ResponseTemplate) {
        let place = "/api.minecraftservices.com/minecraft/profile/lookup/name";
        Mock::given(method("GET"))
            .and(path(format!("{place}/{name}")))
            .and(header("user-agent", &*user_agent(None)))
            .respond_with(response)
            .up_to_n_times(times)
            .expect(times)
            .mount(&self.server)
            .await;
    }

    async fn lookup(&self, name: &str) -> Result<(String, String), Error> {
        let found = Profiles::new(&self.paths)
            .lookup(name, &self.client)
            .await?;
        Ok((found.uuid.to_string(), found.name))
    }

    fn remember(&self, name: &str, looked_up: u64) {
        fs::create_dir_all(&self.paths.cache).unwrap();
        let book = format!(
            r#"{{"notch": {{"uuid": "{NOTCH}", "name": "{name}", "looked_up": {looked_up}}}}}"#
        );
        fs::write(self.paths.cache.join("profiles.json"), book).unwrap();
    }
}

fn notch(name: &str) -> (String, String) {
    (NOTCH.to_owned(), name.to_owned())
}

#[tokio::test]
async fn a_name_is_looked_up_once_and_then_remembered_also_by_the_next_start() {
    let desk = Desk::new().await;
    desk.answer(
        "nOTCH",
        1,
        ResponseTemplate::new(200).set_body_string(ANSWER),
    )
    .await;
    let profiles = Profiles::new(&desk.paths);
    let first = profiles.lookup("nOTCH", &desk.client).await.unwrap();
    assert_eq!((first.uuid.to_string(), first.name), notch("Notch"));
    let again = profiles.lookup("NOTCH", &desk.client).await.unwrap();
    assert_eq!(again.name, "Notch");
    // Another `Profiles` knows only what the file says.
    assert_eq!(desk.lookup("notch").await.unwrap(), notch("Notch"));
}

#[tokio::test]
async fn a_remembered_name_is_asked_again_after_thirty_days() {
    let day = 24 * 60 * 60;
    let desk = Desk::new().await;
    desk.remember("Notch_29", now() - 29 * day);
    assert_eq!(desk.lookup("Notch").await.unwrap(), notch("Notch_29"));

    desk.remember("Notch_31", now() - 31 * day);
    desk.answer(
        "Notch",
        1,
        ResponseTemplate::new(200).set_body_string(ANSWER),
    )
    .await;
    assert_eq!(desk.lookup("Notch").await.unwrap(), notch("Notch"));
    // And the new answer is kept in its place.
    assert_eq!(desk.lookup("Notch").await.unwrap(), notch("Notch"));
}

#[tokio::test]
async fn a_name_nobody_has_and_a_service_that_doesnt_answer_say_so_and_arent_remembered() {
    let desk = Desk::new().await;
    desk.answer("Nobody_7", 1, ResponseTemplate::new(404)).await;
    let refused = desk.lookup("Nobody_7").await.unwrap_err();
    assert_eq!(refused.sentence(), "No player named Nobody_7 exists.");

    let words = "Can't look the name up right now. Try again in a minute, or start the server and \
                 add the player from its console.";
    let html = "<html>Down for maintenance</html>";
    for response in [
        // Once each: somebody waits for the answer.
        ResponseTemplate::new(429).insert_header("retry-after", "60"),
        ResponseTemplate::new(503),
        ResponseTemplate::new(403),
        ResponseTemplate::new(200).set_body_string(html),
    ] {
        desk.answer("Nobody_7", 1, response).await;
        let refused = desk.lookup("Nobody_7").await.unwrap_err();
        assert_eq!(refused.sentence(), words);
        assert_eq!(refused.kind(), ErrorKind::Invalid);
    }
    let nowhere = Endpoints::mock("http://127.0.0.1:9").unwrap();
    let client = Client::new(nowhere, &user_agent(None), ClientOptions::default()).unwrap();
    let refused = Profiles::new(&desk.paths).lookup("Nobody_7", &client).await;
    assert_eq!(refused.unwrap_err().sentence(), words);
}

#[tokio::test]
async fn a_damaged_cache_is_an_empty_one() {
    let desk = Desk::new().await;
    fs::create_dir_all(&desk.paths.cache).unwrap();
    fs::write(desk.paths.cache.join("profiles.json"), "{\"notch\": ").unwrap();
    desk.answer(
        "Notch",
        1,
        ResponseTemplate::new(200).set_body_string(ANSWER),
    )
    .await;
    assert_eq!(desk.lookup("Notch").await.unwrap(), notch("Notch"));
    assert_eq!(desk.lookup("Notch").await.unwrap(), notch("Notch"));
}

#[tokio::test]
#[ignore = "asks Mojang"]
async fn live_profile_lookup() {
    let folder = tempfile::tempdir().unwrap();
    let paths = DataPaths::current(Some(folder.path().to_owned())).unwrap();
    let options = ClientOptions::default();
    let client = Client::new(Endpoints::live().unwrap(), &user_agent(None), options).unwrap();
    let profiles = Profiles::new(&paths);
    let found = profiles.lookup("notch", &client).await.unwrap();
    assert_eq!((found.uuid.to_string(), found.name), notch("Notch"));
    let nobody = "Zq7_nobody_x9_Zq";
    let refused = profiles.lookup(nobody, &client).await.unwrap_err();
    let words = format!("No player named {nobody} exists.");
    assert_eq!(refused.sentence(), words, "{refused:?}");
}
