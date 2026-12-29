use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use prism_rust_core::auth::accounts::OfflinePolicy::{Always, NeedsOwnedAccount};
use prism_rust_core::auth::accounts::Session;
use prism_rust_core::auth::chain::Profile;
use prism_rust_core::auth::secret_store::{MemoryStore, StoreError, StoreErrorKind};
use prism_rust_core::endpoints::Endpoints;
use prism_rust_core::error::ErrorKind;
use tokio::runtime::Handle;
use tokio::sync::mpsc::unbounded_channel;
use wiremock::matchers::path;
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::sign_in::{CoreSignIn, Refusal, SignInFlow};
use super::*;

/// The build's client ID, made up.
pub const CLIENT: &str = "a-client-of-the-tests";

/// A finished sign-in of this player. Another build's when `client` isn't [`CLIENT`]. Its Minecraft
/// token is already too old to play with.
pub fn signed_in(name: &str, client: &str) -> Box<SignedIn> {
    let uuid = name
        .bytes()
        .fold(7_u64, |sum, byte| sum.wrapping_mul(31) + u64::from(byte));
    Box::new(SignedIn {
        profile: Profile {
            uuid: format!("{uuid:032x}").parse().unwrap(),
            name: name.to_owned(),
        },
        minecraft_token: Secret::new("minecraft-token"),
        expires_at: SystemTime::now() - Duration::from_secs(60),
        refresh_token: Secret::new("refresh-token"),
        client_id: Secret::new(client),
    })
}

/// A password store that a test can break. A clone is the same store.
#[derive(Clone, Default)]
pub struct Store {
    kept: Arc<MemoryStore>,
    /// How every call fails.
    pub broken: Arc<Mutex<Option<StoreErrorKind>>>,
    /// Whether it lets go of nothing but its own test entry.
    pub stuck: Arc<Mutex<bool>>,
}

impl Store {
    fn check(&self) -> Result<(), StoreError> {
        match *self.broken.lock().unwrap() {
            Some(kind) => Err(StoreError::new(kind, "nothing answers")),
            None => Ok(()),
        }
    }
}

impl SecretStore for Store {
    fn get(&self, key: &str) -> Result<Option<Secret>, StoreError> {
        self.check()?;
        self.kept.get(key)
    }

    fn set(&self, key: &str, secret: &Secret) -> Result<(), StoreError> {
        self.check()?;
        self.kept.set(key, secret)
    }

    fn delete(&self, key: &str) -> Result<bool, StoreError> {
        self.check()?;
        if *self.stuck.lock().unwrap() && !key.starts_with("probe") {
            return Err(StoreError::new(StoreErrorKind::Other, "it is locked"));
        }
        self.kept.delete(key)
    }
}

pub fn config(endpoints: Endpoints) -> ChainConfig {
    ChainConfig::new(Some(CLIENT), endpoints)
}

struct Folder {
    paths: DataPaths,
    store: Store,
    _folder: tempfile::TempDir,
}

impl Folder {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let paths = DataPaths::current(Some(folder.path().to_owned())).unwrap();
        paths.ensure().unwrap();
        Self {
            paths,
            store: Store::default(),
            _folder: folder,
        }
    }

    /// As one start of the app does.
    async fn start(&self, policy: OfflinePolicy, offline_name: &str) -> AccountList {
        // No request may leave this computer.
        let nowhere = Endpoints::mock("http://127.0.0.1:9").unwrap();
        let store = self.store.clone();
        let loaded = load(&self.paths, config(nowhere), policy, store, offline_name).await;
        loaded.unwrap().accounts
    }
}

fn names(accounts: &AccountList) -> Vec<String> {
    let accounts = accounts.list().into_iter();
    accounts.map(|account| account.name).collect()
}

#[tokio::test]
async fn the_first_start_makes_one_offline_profile_and_only_once() {
    let folder = Folder::new();
    let accounts = folder.start(Always, "Alex_01").await;
    let active = accounts.active().unwrap();
    assert_eq!(
        (&*active.name, active.kind),
        ("Alex_01", AccountKind::Offline)
    );
    let session = accounts.sign_in(&active.id).await.unwrap().session;
    let name = "Alex_01".to_owned();
    assert_eq!(session, Session::Offline { name });

    // The name in the settings changed since.
    let again = folder.start(Always, "Steve_02").await;
    assert_eq!(names(&again), ["Alex_01"]);
    assert_eq!(again.active().unwrap().id, active.id);

    let _ = again.remove(&active.id).await.unwrap();
    assert!(names(&folder.start(Always, "Alex_01").await).is_empty());
}

#[tokio::test]
async fn a_first_start_that_needs_an_owned_account_makes_none() {
    let folder = Folder::new();
    let accounts = folder.start(NeedsOwnedAccount, "Alex_01").await;
    assert!(accounts.list().is_empty());
    assert!(!folder.paths.root.join("accounts.toml").exists());
}

/// The accounts file of the version before, with keys nobody knows.
#[tokio::test]
async fn an_older_list_is_read_and_a_change_keeps_what_it_doesnt_know() {
    let folder = Folder::new();
    let file = folder.paths.root.join("accounts.toml");
    let text = r#"
        format_version = 1
        active = "0000000b"
        colour = "green"

        [[accounts]]
        id = "0000000a"
        kind = "microsoft"
        name = "Birch_Wood"
        uuid = "00000000-0000-4000-8000-00000000000a"
        owns_game = true
        checked_at = 1798000000
        client_id_hash = "0123456789abcdef"
        secret_parts = 2

        [[accounts]]
        id = "0000000b"
        kind = "offline"
        name = "Alex_01"
        uuid = "00000000-0000-3000-8000-00000000000b"
        skin = "striped"
    "#;
    std::fs::write(&file, text).unwrap();
    let accounts = folder.start(Always, "Player").await;
    assert_eq!(names(&accounts), ["Birch_Wood", "Alex_01"]);
    assert_eq!(accounts.active().unwrap().id, "0000000b");

    let warning = Change::Use("0000000a".to_owned()).apply(&accounts).await;
    assert_eq!(warning.unwrap(), None);
    assert_eq!(accounts.active().unwrap().id, "0000000a");
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(saved.contains("colour = \"green\"") && saved.contains("skin = \"striped\""));
}

#[tokio::test]
async fn a_row_says_what_each_account_needs() {
    let folder = Folder::new();
    let accounts = folder.start(NeedsOwnedAccount, "").await;
    assert_eq!(Listed::from(&accounts), Listed::default());
    for (name, client) in [
        ("Birch_Wood", CLIENT),
        ("Old_Oak", "another build"),
        ("Tall_Pine", CLIENT),
    ] {
        let change = Change::AddMicrosoft(signed_in(name, client));
        assert_eq!(change.apply(&accounts).await.unwrap(), None);
    }
    let change = Change::AddOffline("Alex_01".to_owned());
    change.apply(&accounts).await.unwrap();

    // The last one's game is gone.
    let file = folder.paths.root.join("accounts.toml");
    let text = std::fs::read_to_string(&file).unwrap();
    let (before, last) = text.split_once("Tall_Pine").unwrap();
    let last = last.replacen("owns_game = true", "owns_game = false", 1);
    std::fs::write(&file, format!("{before}Tall_Pine{last}")).unwrap();

    let listed = Listed::from(&folder.start(NeedsOwnedAccount, "").await);
    let rows = listed.rows.iter();
    let rows: Vec<_> = rows
        .map(|row| {
            (
                &*row.name,
                row.kind,
                row.state,
                row.needs_care,
                row.is_active,
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("Birch_Wood", "Microsoft", "Owns Minecraft", false, true),
            ("Old_Oak", "Microsoft", "Sign in again", true, false),
            (
                "Tall_Pine",
                "Microsoft",
                "Doesn't own Minecraft",
                true,
                false
            ),
            ("Alex_01", "Offline", "", false, false),
        ]
    );
    assert!(listed.can_add_offline);
}

fn row(id: &str, name: &str, is_active: bool) -> Row {
    Row {
        id: id.to_owned(),
        name: name.to_owned(),
        kind: "Offline",
        state: "",
        needs_care: false,
        is_active,
    }
}

/// With two accounts, the first one active.
fn ready() -> AccountsScreen {
    let mut screen = AccountsScreen::default();
    screen.handle(Event::Loaded(Ok(vec![])));
    screen.set_listed(Listed {
        rows: vec![
            row("0000000a", "Alex_01", true),
            row("0000000b", "Bo_02", false),
        ],
        can_add_offline: true,
    });
    screen
}

fn failure() -> Failure {
    Failure {
        words: "It broke.".to_owned(),
        details: "how".to_owned(),
    }
}

fn text(screen: &AccountsScreen) -> String {
    screen.sign_in_dialog().unwrap().text
}

fn refusal(kind: Kind) -> News {
    News::Ended(Err(Refusal {
        kind,
        general: ErrorKind::Other,
        details: "how".to_owned(),
    }))
}

#[test]
fn a_sign_in_goes_through_its_steps_to_an_account() {
    let mut screen = ready();
    let effect = screen.handle(Event::AddMicrosoft);
    assert!(matches!(effect, Some(Effect::SignIn(Way::Browser, 1))));
    assert_eq!(text(&screen), "Sign in with Microsoft in your browser.");
    let dialog = screen.sign_in_dialog().unwrap();
    assert!(dialog.can_use_code && dialog.can_cancel && dialog.code.is_empty());
    assert!(!screen.can_change());

    for (step, words) in [
        (Step::Xbox, "Checking your Xbox profile"),
        (Step::Ownership, "Checking you own Minecraft"),
        (Step::PlayerName, "Getting your player name"),
    ] {
        assert!(screen.handle(Event::SignIn(1, News::Step(step))).is_none());
        assert_eq!(text(&screen), words);
        assert!(!screen.sign_in_dialog().unwrap().can_use_code);
    }

    let done = News::Ended(Ok(signed_in("Birch_Wood", CLIENT)));
    let Some(Effect::Change(Change::AddMicrosoft(signed_in))) =
        screen.handle(Event::SignIn(1, done))
    else {
        panic!("nobody was added");
    };
    assert_eq!(signed_in.profile.name, "Birch_Wood");
    // It is being saved: too late to cancel.
    assert!(screen.is_busy() && !screen.sign_in_dialog().unwrap().can_cancel);
    assert!(screen.handle(Event::Cancel).is_none());
    screen.handle(Event::Changed(Ok(Some("Core's warning."))));
    assert!(screen.sign_in_dialog().is_none() && screen.can_change());
    assert_eq!(screen.notices().collect::<Vec<_>>(), ["Core's warning."]);
}

#[test]
fn a_code_takes_the_browsers_place() {
    for why in [
        Event::UseCode,
        Event::SignIn(1, refusal(Kind::NoListener)),
        Event::SignIn(1, News::NoBrowser),
    ] {
        let mut screen = ready();
        screen.handle(Event::AddMicrosoft);
        let effect = screen.handle(why);
        assert!(matches!(effect, Some(Effect::SignIn(Way::Code, 2))));
        assert_eq!(text(&screen), "Asking Microsoft for a code.");
        assert!(!screen.sign_in_dialog().unwrap().can_use_code);
        assert!(screen.handle(Event::OpenPage).is_none());

        // The browser's sign-in ends because the code's began.
        screen.handle(Event::SignIn(1, refusal(Kind::Cancelled)));
        assert_eq!(text(&screen), "Asking Microsoft for a code.");
        let code = News::Code {
            code: Secret::new("ABCD-1234"),
            page: "https://example.com/link".to_owned(),
        };
        screen.handle(Event::SignIn(2, code));
        assert_eq!(
            text(&screen),
            "Open https://example.com/link and enter this code:"
        );
        assert_eq!(screen.sign_in_dialog().unwrap().code, "ABCD-1234");
        let effect = screen.handle(Event::OpenPage);
        assert!(
            matches!(effect, Some(Effect::OpenLink(page)) if page == "https://example.com/link")
        );
    }
}

#[test]
fn nothing_comes_of_a_cancelled_sign_in() {
    let mut screen = ready();
    screen.handle(Event::AddMicrosoft);
    let effect = screen.handle(Event::Cancel);
    assert!(matches!(effect, Some(Effect::CancelSignIn)));
    assert!(screen.sign_in_dialog().is_none() && screen.problem().is_none());
    assert_eq!(screen.status(), "Sign-in was cancelled.");

    // It was over before the cancel reached it, and then the next one runs.
    let done = || News::Ended(Ok(signed_in("Birch_Wood", CLIENT)));
    assert!(screen.handle(Event::SignIn(1, done())).is_none());
    screen.handle(Event::AddMicrosoft);
    assert_eq!(screen.status(), "");
    assert!(screen.handle(Event::SignIn(1, done())).is_none());
    assert!(!screen.is_busy());
}

#[test]
fn a_game_that_starts_ends_a_sign_in_and_lets_nothing_change() {
    let mut screen = ready();
    screen.handle(Event::AddMicrosoft);
    let effect = screen.set_game_starts(true);
    assert!(matches!(effect, Some(Effect::CancelSignIn)));
    assert!(screen.sign_in_dialog().is_none() && !screen.can_change());
    for event in [
        Event::AddMicrosoft,
        Event::AddOffline,
        Event::Use("0000000b".to_owned()),
        Event::AskRemove("0000000a".to_owned()),
    ] {
        assert!(screen.handle(event).is_none());
    }
    assert!(screen.form().is_none() && screen.question().is_empty());
    assert!(screen.set_game_starts(false).is_none());
    assert!(screen.can_change());

    // The question was open when the game began to start.
    screen.handle(Event::AskRemove("0000000a".to_owned()));
    screen.set_game_starts(true);
    assert!(screen.handle(Event::Remove).is_none());
}

#[test]
fn an_offline_name_that_is_refused_can_be_mended() {
    let mut screen = ready();
    screen.handle(Event::AddOffline);
    assert_eq!(screen.form().unwrap().name, "");
    screen.handle(Event::Rename(" no ".to_owned()));
    let effect = screen.handle(Event::Save);
    assert!(matches!(effect, Some(Effect::Change(Change::AddOffline(name))) if name == "no"));
    assert!(screen.handle(Event::Save).is_none(), "it is on its way");
    screen.handle(Event::Changed(Err(failure())));
    let form = screen.form().unwrap();
    assert_eq!((form.name, form.problem), (" no ", Some(&failure())));
    assert!(screen.problem().is_none());
    screen.handle(Event::Rename("Nora".to_owned()));
    assert!(screen.form().unwrap().problem.is_none());
    screen.handle(Event::Save);
    screen.handle(Event::Changed(Ok(None)));
    assert!(screen.form().is_none());

    screen.set_listed(Listed::default());
    screen.handle(Event::AddOffline);
    assert!(screen.form().is_none(), "where nobody may");
}

#[test]
fn a_removal_is_asked_and_what_core_says_of_it_is_shown() {
    let mut screen = ready();
    let ask = || Event::AskRemove("0000000b".to_owned());
    screen.handle(ask());
    assert_eq!(
        screen.question(),
        "Remove Bo_02 from Prism Rust? You can add it again later."
    );
    screen.handle(Event::Keep);
    assert!(screen.question().is_empty() && screen.can_change());
    assert!(screen.handle(Event::Remove).is_none());

    screen.handle(ask());
    let effect = screen.handle(Event::Remove);
    assert!(matches!(effect, Some(Effect::Change(Change::Remove(id))) if id == "0000000b"));
    assert!(screen.question().is_empty() && !screen.can_change());
    screen.handle(Event::Changed(Err(failure())));
    assert_eq!(screen.problem(), Some(&failure()));

    screen.handle(ask());
    assert!(screen.problem().is_none());
    screen.handle(Event::Remove);
    screen.handle(Event::Changed(Ok(Some("Something stays."))));
    assert_eq!(screen.notices().collect::<Vec<_>>(), ["Something stays."]);
    let effect = screen.handle(Event::Use("0000000a".to_owned()));
    assert!(matches!(effect, Some(Effect::Change(Change::Use(id))) if id == "0000000a"));
    assert_eq!(screen.notices().count(), 0);
}

#[test]
fn a_list_that_couldnt_be_read_can_be_tried_again() {
    let mut screen = AccountsScreen::default();
    assert_eq!(screen.in_their_place(), "Loading...");
    assert_eq!(screen.chip(), ("Loading...", ""));
    assert!(screen.handle(Event::AddMicrosoft).is_none());
    screen.handle(Event::Loaded(Err(failure())));
    assert_eq!(
        (screen.in_their_place(), screen.chip().0),
        ("", "Not signed in")
    );
    assert!(screen.can_retry() && !screen.can_change());

    assert!(matches!(screen.handle(Event::Retry), Some(Effect::Load)));
    screen.handle(Event::Loaded(Ok(vec!["No password store."])));
    screen.set_listed(Listed::default());
    assert!(!screen.can_retry() && screen.can_change());
    assert_eq!(screen.in_their_place(), "No accounts yet.");
    // It holds for as long as the app runs.
    screen.handle(Event::AddMicrosoft);
    screen.handle(Event::Cancel);
    assert_eq!(screen.notices().collect::<Vec<_>>(), ["No password store."]);
}

/// The real chain, with a server on this computer in Microsoft's place.
mod over_core {
    use serde_json::json;
    use tokio::sync::mpsc::UnboundedReceiver;
    use tokio::time::timeout;

    use super::*;

    /// Far longer than any answer takes. Only a sign-in that never ends lasts this long.
    const LONG: Duration = Duration::from_secs(60);

    const MICROSOFT: &str = "/login.microsoftonline.com/consumers/oauth2/v2.0";

    async fn answer(server: &MockServer, call: &str, status: u16, body: serde_json::Value) {
        let answer = ResponseTemplate::new(status).set_body_json(body);
        Mock::given(path(call))
            .respond_with(answer)
            .mount(server)
            .await;
    }

    async fn microsoft() -> MockServer {
        let server = MockServer::start().await;
        let code = json!({
            "device_code": "device", "user_code": "ABCD-1234", "message": "",
            "verification_uri": "https://example.com/link", "expires_in": 900, "interval": 0,
        });
        answer(&server, &format!("{MICROSOFT}/devicecode"), 200, code).await;
        let tokens = json!({ "access_token": "access", "refresh_token": "refresh" });
        answer(&server, &format!("{MICROSOFT}/token"), 200, tokens).await;
        server
    }

    fn flow(client: Option<&str>, server: &MockServer) -> CoreSignIn {
        let config = ChainConfig::new(client, Endpoints::mock(&server.uri()).unwrap());
        CoreSignIn::new(config, "logs".into(), Handle::current())
    }

    fn start(flow: &CoreSignIn, way: Way) -> UnboundedReceiver<News> {
        let (sender, news) = unbounded_channel();
        flow.start(
            way,
            Arc::new(move |news| {
                let _ = sender.send(news);
            }),
        );
        news
    }

    /// `None` once the sign-in has said its last.
    async fn next(news: &mut UnboundedReceiver<News>) -> Option<News> {
        timeout(LONG, news.recv()).await.expect("no news")
    }

    #[tokio::test]
    async fn it_tells_the_code_each_step_and_xboxs_refusal_with_its_number() {
        let server = microsoft().await;
        let claims = json!({ "Token": "xbox", "DisplayClaims": { "xui": [{ "uhs": "1" }] } });
        let user = "/user.auth.xboxlive.com/user/authenticate";
        answer(&server, user, 200, claims).await;
        let refused = json!({ "XErr": 2148916238_u64 });
        answer(
            &server,
            "/xsts.auth.xboxlive.com/xsts/authorize",
            401,
            refused,
        )
        .await;

        let mut news = start(&flow(Some(CLIENT), &server), Way::Code);
        let Some(News::Code { code, page }) = next(&mut news).await else {
            panic!("no code");
        };
        assert_eq!(
            (code.expose(), &*page),
            ("ABCD-1234", "https://example.com/link")
        );
        assert!(matches!(
            next(&mut news).await,
            Some(News::Step(Step::Xbox))
        ));
        let Some(News::Ended(Err(refusal))) = next(&mut news).await else {
            panic!("not refused");
        };
        let words = messages::no_sign_in(refusal.kind, refusal.general);
        assert!(words.starts_with("This child account isn't in a Microsoft family."));
        assert!(
            refusal.details.contains("Xbox error 2148916238"),
            "{}",
            refusal.details
        );
        assert!(refusal.details.ends_with("\n\nLog: logs"));
        assert!(next(&mut news).await.is_none(), "that was the last of it");
    }

    #[tokio::test]
    async fn without_a_client_id_neither_way_starts() {
        let server = MockServer::start().await;
        for way in [Way::Browser, Way::Code] {
            let ended = next(&mut start(&flow(None, &server), way)).await;
            let Some(News::Ended(Err(refusal))) = ended else {
                panic!("{ended:?}");
            };
            assert_eq!(refusal.kind, Kind::NotAvailable);
        }
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    /// Microsoft says that the player hasn't typed the code yet, for as long as anybody asks.
    #[tokio::test]
    async fn a_second_start_and_a_cancel_each_end_the_one_that_runs() {
        let server = MockServer::start().await;
        let code = json!({
            "device_code": "device", "user_code": "ABCD-1234", "message": "",
            "verification_uri": "https://example.com/link", "expires_in": 900, "interval": 600,
        });
        answer(&server, &format!("{MICROSOFT}/devicecode"), 200, code).await;
        let flow = flow(Some(CLIENT), &server);
        let mut first = start(&flow, Way::Code);
        assert!(matches!(next(&mut first).await, Some(News::Code { .. })));
        let mut second = start(&flow, Way::Code);
        let is_cancelled = |news| matches!(news, Some(News::Ended(Err(refusal))) if refusal.kind == Kind::Cancelled);
        assert!(is_cancelled(next(&mut first).await));
        assert!(matches!(next(&mut second).await, Some(News::Code { .. })));
        flow.cancel();
        assert!(is_cancelled(next(&mut second).await));
    }
}
