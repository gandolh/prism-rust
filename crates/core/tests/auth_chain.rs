//! Signing in through the public API, against the fake services. No test waits: the clock jumps.
#![cfg(test)]

use std::error::Error as StdError;
use std::fmt::{self, Write as _};
use std::future::poll_fn;
use std::io;
use std::pin::pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use prism_rust_core::auth::chain::{self, Step};
use prism_rust_core::auth::fake::{Call, FakeServices, PLAYER_ID, PLAYER_NAME, Trouble, USER_CODE};
use prism_rust_core::auth::{ChainConfig, Error, Kind, LoginApi, Secret, XboxRefusal, msa};
use prism_rust_core::endpoints::Endpoints;
use prism_rust_core::error::Error as CoreError;
use prism_rust_core::net::Url;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::{self, Instant};
use tokio_util::sync::CancellationToken;
use tracing::field::Field;
use tracing::{Event, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::layer::{Context, SubscriberExt as _};
use tracing_subscriber::util::SubscriberInitExt as _;

const GO_BACK: &str = "You can close this tab and go back to Prism Rust.";
/// Everything after the browser, or after a refresh.
const REST: [Call; 6] = [
    Call::Token,
    Call::XboxUser,
    Call::Xsts,
    Call::Login,
    Call::Entitlements,
    Call::Profile,
];

fn never() -> CancellationToken {
    CancellationToken::new()
}

/// Fails when any of the fake's tokens, its codes or the client ID is in `shown`.
fn assert_hides(fake: &FakeServices, shown: &str) {
    let lower = shown.to_lowercase();
    for secret in fake.secrets() {
        assert!(!lower.contains(&secret.to_lowercase()), "{shown}");
    }
}

/// All an error can print: its own two forms, its causes', and what the dev CLI makes of it.
fn printed(err: Error) -> String {
    let mut text = format!("{err}\n{err:?}\n");
    let mut cause = err.source();
    while let Some(err) = cause {
        write!(text, "{err}\n{err:?}\n").unwrap();
        cause = err.source();
    }
    let core = CoreError::from(err);
    write!(text, "{core}\n{core:?}\n{}", core.sentence()).unwrap();
    text
}

// Waits

/// Tells when a sign-in starts one of its waits, which it logs just before it sleeps.
struct WaitStarts(mpsc::UnboundedSender<()>);

impl<S: Subscriber> Layer<S> for WaitStarts {
    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        event.record(&mut |field: &Field, _: &dyn fmt::Debug| {
            if field.name() == "seconds" {
                let _ = self.0.send(());
            }
        });
    }
}

/// Runs a sign-in, and gives the length of each of its waits in seconds.
///
/// The clock is paused only while the sign-in sleeps. Tokio then jumps to the end of the sleep, and
/// how far it jumped is the wait. Paused for longer, it would jump over the HTTP client's timeouts
/// too, while the fake is still answering.
async fn skipping_waits<T>(sign_in: impl Future<Output = T>) -> (T, Vec<u64>) {
    let (sender, mut starts) = mpsc::unbounded_channel();
    let _log = tracing_subscriber::registry()
        .with(WaitStarts(sender))
        .set_default();
    let mut sign_in = pin!(sign_in);
    let mut paused = None;
    let mut waits = Vec::new();
    let ended = poll_fn(|cx| {
        if let Some(start) = paused.take_if(|start| Instant::now() > *start) {
            waits.push(start.elapsed().as_secs_f64().round() as u64);
            time::resume();
        }
        let polled = sign_in.as_mut().poll(cx);
        if starts.try_recv().is_ok() {
            time::pause();
            paused = Some(Instant::now());
        }
        polled
    });
    (ended.await, waits)
}

// The browser

/// A browser that opens the page and follows Microsoft back to this computer.
async fn browse(url: String) -> String {
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    client.get(url).send().await.unwrap().text().await.unwrap()
}

/// Where the fake Microsoft sends the browser, without going there.
async fn microsoft_answer(page: &str) -> Url {
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let response = client.get(page).send().await.unwrap();
    let location = response.headers()["location"].to_str().unwrap();
    location.parse().unwrap()
}

/// A sign-in that waits for the browser, in a task of its own.
struct Waiting {
    task: JoinHandle<Result<msa::MicrosoftTokens, Error>>,
    page: Url,
    port: u16,
    cancel: CancellationToken,
}

impl Waiting {
    async fn start(config: ChainConfig) -> Self {
        let cancel = CancellationToken::new();
        let token = cancel.clone();
        let (sender, page) = oneshot::channel();
        let task = tokio::spawn(async move {
            let open = |url: &str| sender.send(url.to_owned()).unwrap();
            msa::browser_sign_in(&config, open, &token).await
        });
        let page: Url = page.await.unwrap().parse().unwrap();
        let mut waiting = Self {
            task,
            page,
            port: 0,
            cancel,
        };
        let home: Url = waiting.asked_for("redirect_uri").parse().unwrap();
        assert_eq!(home.host_str(), Some("localhost"));
        waiting.port = home.port().unwrap();
        waiting
    }

    fn asked_for(&self, name: &str) -> String {
        let mut pairs = self.page.query_pairs();
        pairs.find(|(key, _)| key == name).unwrap().1.into_owned()
    }

    /// Sends bytes to the listener and reads the answer to its end. A reset after it would make some
    /// browsers show an error in its place.
    async fn send(&self, request: &str) -> String {
        let mut stream = self.connect().await;
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).await.unwrap();
        let reset = stream.take_error().unwrap();
        assert!(reset.is_none(), "{reset:?} after {answer}");
        answer
    }

    async fn connect(&self) -> TcpStream {
        TcpStream::connect(("127.0.0.1", self.port)).await.unwrap()
    }

    async fn get(&self, target: &str) -> String {
        let request = format!("GET {target} HTTP/1.1\r\nHost: localhost\r\n\r\n");
        self.send(&request).await
    }

    /// How it ended, after a look that its port is free again.
    async fn end(self) -> Result<msa::MicrosoftTokens, Error> {
        let ended = self.task.await.unwrap();
        for address in ["127.0.0.1", "::1"] {
            let bound = std::net::TcpListener::bind((address, self.port));
            // A computer without IPv6 can't have it in use.
            let free = bound.map_or_else(|err| err.kind() != io::ErrorKind::AddrInUse, |_| true);
            assert!(free, "{address}:{} is still taken", self.port);
        }
        ended
    }
}

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn the_browser_signs_in_and_nothing_secret_is_logged_or_printed() {
    let fake = FakeServices::start().await;
    let log = Log::default();
    let writer = log.clone();
    // Every level, of the HTTP client's libraries too.
    let layer = tracing_subscriber::fmt::layer().with_writer(move || writer.clone());
    let _log = tracing_subscriber::registry().with(layer).set_default();

    let config = fake.config();
    let waiting = Waiting::start(config.clone()).await;
    let state = waiting.asked_for("state");
    assert_eq!(state.len(), 43);
    assert_eq!(browse(waiting.page.to_string()).await, GO_BACK);
    let tokens = waiting.end().await.unwrap();
    assert_eq!(fake.asked(), [Call::Authorize, Call::Token]);

    let steps = Mutex::new(Vec::new());
    let before = SystemTime::now();
    let on_step = |step| steps.lock().unwrap().push(step);
    let signed_in = chain::finish(&config, tokens.clone(), on_step, &never()).await;
    let signed_in = signed_in.unwrap();

    assert_eq!(fake.asked()[1..], REST);
    let steps = steps.into_inner().unwrap();
    assert_eq!(steps, [Step::Xbox, Step::Ownership, Step::PlayerName]);
    assert_eq!(signed_in.profile.name, PLAYER_NAME);
    assert_eq!(signed_in.profile.uuid.simple().to_string(), PLAYER_ID);
    let lasts = signed_in.expires_at.duration_since(before).unwrap();
    assert_eq!(lasts.as_secs() / 60, 24 * 60);
    assert_eq!(signed_in.refresh_token, tokens.refresh_token);

    let written = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    assert!(written.contains("TRACE"), "{written}");
    assert!(!written.contains(&state), "{written}");
    assert_hides(&fake, &written);
    let shown = format!("{signed_in:?} {tokens:?} {config:?}");
    assert!(shown.contains("client_id: <redacted>"), "{shown}");
    assert_hides(&fake, &shown);
    assert_hides(&fake, &signed_in.minecraft_token.to_string());
}

#[tokio::test]
async fn an_answer_without_this_sign_ins_state_fails_it() {
    let fake = FakeServices::start().await;
    for wrong in [
        "/?code=stolen&state=somebody-elses",
        "/?code=stolen",
        "/?code=stolen&state=",
        // Nothing that comes without the state is believed, a refusal neither.
        "/?error=access_denied",
        "/",
    ] {
        let waiting = Waiting::start(fake.config()).await;
        waiting.get(wrong).await;
        let err = waiting.end().await.unwrap_err();
        assert_eq!(err.kind(), Kind::Protocol, "{wrong}");
        assert!(!printed(err).contains("stolen"));
    }
    // The right one, but not alone.
    let waiting = Waiting::start(fake.config()).await;
    let state = waiting.asked_for("state");
    let twice = format!("/?code=stolen&state={state}&state=another");
    waiting.get(&twice).await;
    assert_eq!(waiting.end().await.unwrap_err().kind(), Kind::Protocol);
    assert_eq!(fake.asked(), []);
}

#[tokio::test]
async fn microsofts_refusal_comes_back_through_the_browser() {
    let fake = FakeServices::start().await;
    for (answer, kind) in [
        ("error=access_denied", Kind::Cancelled),
        ("error=unauthorized_client", Kind::AppNotRegistered),
        ("error=server_error", Kind::ServiceDown),
        ("error=invalid_request&code=stolen", Kind::Protocol),
        ("code=", Kind::Protocol),
        ("", Kind::Protocol),
    ] {
        let waiting = Waiting::start(fake.config()).await;
        let id = waiting.asked_for("client_id").to_uppercase();
        let state = waiting.asked_for("state");
        let target = format!("/?{answer}&error_description=No+app+{id}&state={state}");
        assert!(waiting.get(&target).await.ends_with(GO_BACK));
        let err = waiting.end().await.unwrap_err();
        assert_eq!(err.kind(), kind, "{answer}");
        let shown = printed(err);
        assert_hides(&fake, &shown);
        assert!(!shown.contains("stolen"), "{shown}");
    }
    assert_eq!(fake.asked(), []);
}

#[tokio::test]
async fn whatever_else_connects_is_turned_away_and_the_redirect_still_counts() {
    let fake = FakeServices::start().await;
    let waiting = Waiting::start(fake.config()).await;
    // Browsers open a connection ahead of time, and may never use it.
    let silent = waiting.connect().await;
    let mut unfinished = waiting.connect().await;
    unfinished.write_all(b"GET /?code=").await.unwrap();
    drop(waiting.connect().await);

    let back = microsoft_answer(waiting.page.as_str()).await;
    let query = back.query().unwrap();
    for (request, answer) in [
        ("GET /favicon.ico HTTP/1.1".to_owned(), "404"),
        (format!("GET /other?{query} HTTP/1.1"), "404"),
        (format!("POST /?{query} HTTP/1.1"), "404"),
        ("not a request".to_owned(), "404"),
        (
            format!("GET /?{query}&{} HTTP/1.1", "x".repeat(9000)),
            "414",
        ),
    ] {
        let answered = waiting.send(&format!("{request}\r\n\r\n")).await;
        let status = format!("HTTP/1.1 {answer} ");
        assert!(answered.starts_with(&status), "{request}: {answered}");
        assert!(!waiting.task.is_finished(), "{request}");
    }
    assert_eq!(fake.asked(), [Call::Authorize]);

    // `localhost` shares its cookies between ports, so a developer's browser can send a lot.
    let cookies = format!("Cookie: {}\r\n", "c".repeat(20_000));
    let request = format!("GET /?{query} HTTP/1.1\r\nHost: localhost\r\n{cookies}\r\n");
    assert!(waiting.send(&request).await.ends_with(GO_BACK));
    waiting.end().await.unwrap();
    drop((silent, unfinished));
}

#[tokio::test]
async fn two_sign_ins_at_once_keep_apart() {
    let fake = FakeServices::start().await;
    let first = Waiting::start(fake.config()).await;
    let second = Waiting::start(fake.config()).await;
    let third = Waiting::start(fake.config()).await;
    assert_ne!(first.port, second.port);

    // The first one's answer, at the third one's door.
    let astray = microsoft_answer(first.page.as_str()).await;
    let target = format!("/?{}", astray.query().unwrap());
    third.get(&target).await;
    assert_eq!(third.end().await.unwrap_err().kind(), Kind::Protocol);

    // They finish in the other order than they started in.
    assert_eq!(browse(second.page.to_string()).await, GO_BACK);
    let second = second.end().await.unwrap();
    assert!(!first.task.is_finished());
    assert_eq!(browse(first.page.to_string()).await, GO_BACK);
    let first = first.end().await.unwrap();
    assert!(first.refresh_token != second.refresh_token);
}

#[tokio::test]
async fn a_cancelled_sign_in_frees_its_port() {
    let fake = FakeServices::start().await;
    let waiting = Waiting::start(fake.config()).await;
    let _silent = waiting.connect().await;
    waiting.cancel.cancel();
    assert_eq!(waiting.end().await.unwrap_err().kind(), Kind::Cancelled);

    // Cancelled before it starts, it opens nothing.
    let cancel = never();
    cancel.cancel();
    let config = fake.config();
    let open = |url: &str| panic!("opened {url}");
    let ended = msa::browser_sign_in(&config, open, &cancel).await;
    assert_eq!(ended.unwrap_err().kind(), Kind::Cancelled);
}

#[tokio::test]
async fn the_browser_gets_ten_minutes() {
    let fake = FakeServices::start().await;
    time::pause();
    let start = Instant::now();
    let waiting = Waiting::start(fake.config()).await;
    let _silent = waiting.connect().await;
    assert_eq!(waiting.end().await.unwrap_err().kind(), Kind::CodeExpired);
    assert_eq!(start.elapsed().as_secs(), 600);
}

// The device code

/// Signs in with a device code. Also gives what the player was shown.
async fn type_code(
    config: &ChainConfig,
) -> (Result<msa::MicrosoftTokens, Error>, String, Vec<u64>) {
    let mut shown = String::new();
    let cancel = never();
    let show = |code: &msa::DeviceCode| {
        shown = format!("{} {}", code.user_code, code.verification_uri);
        assert!(code.message.contains(&code.user_code));
    };
    let sign_in = msa::device_code_sign_in(config, show, &cancel);
    let (ended, waits) = skipping_waits(sign_in).await;
    (ended, shown, waits)
}

#[tokio::test]
async fn a_typed_code_signs_in_at_microsofts_pace() {
    let fake = FakeServices::start().await;
    fake.plan(Call::Token, Trouble::OAuth("authorization_pending"));
    fake.plan(Call::Token, Trouble::OAuth("slow_down"));
    fake.plan(Call::Token, Trouble::OAuth("authorization_pending"));
    let (ended, shown, waits) = type_code(&fake.config()).await;
    assert_eq!(shown, format!("{USER_CODE} https://www.microsoft.com/link"));
    // The fake asks for 5 seconds; `slow_down` adds 5 for good.
    assert_eq!(waits, [5, 5, 10, 10]);
    let tokens = ended.unwrap();

    let config = fake.config();
    let signed_in = chain::finish(&config, tokens, |_| (), &never()).await;
    assert_eq!(signed_in.unwrap().profile.name, PLAYER_NAME);
}

#[tokio::test]
async fn a_poll_without_an_answer_doubles_the_wait() {
    let fake = FakeServices::start().await;
    fake.plan(Call::Token, Trouble::Status(503));
    fake.plan(Call::Token, Trouble::OAuth("authorization_pending"));
    let (ended, _, waits) = type_code(&fake.config()).await;
    ended.unwrap();
    assert_eq!(waits, [5, 10, 10]);
}

#[tokio::test]
async fn a_code_that_fails_says_why() {
    let fake = FakeServices::start().await;
    for (error, kind) in [
        ("authorization_declined", Kind::Declined),
        ("expired_token", Kind::CodeExpired),
        ("bad_verification_code", Kind::Protocol),
        ("access_denied", Kind::Cancelled),
        ("invalid_client", Kind::AppNotRegistered),
    ] {
        fake.plan(Call::Token, Trouble::OAuth(error));
        let (ended, _, waits) = type_code(&fake.config()).await;
        let err = ended.unwrap_err();
        assert_eq!((err.kind(), waits), (kind, vec![5]), "{error}");
        assert_hides(&fake, &printed(err));
    }

    // The code itself refused: there is nothing to show.
    fake.plan(Call::DeviceCode, Trouble::OAuth("unauthorized_client"));
    let (ended, shown, waits) = type_code(&fake.config()).await;
    let err = ended.unwrap_err();
    assert_eq!(err.kind(), Kind::AppNotRegistered);
    let text = printed(err);
    assert!(text.contains("unauthorized_client. AADSTS700016"), "{text}");
    assert_hides(&fake, &text);
    assert_eq!((shown.as_str(), waits), ("", vec![]));
}

#[tokio::test]
async fn a_code_nobody_types_expires_by_our_clock_too() {
    let fake = FakeServices::start().await;
    let times = Trouble::CodeTimes {
        expires_in: 12,
        interval: 5,
    };
    fake.plan(Call::DeviceCode, times);
    fake.plan(Call::Token, Trouble::OAuth("authorization_pending"));
    fake.plan(Call::Token, Trouble::OAuth("authorization_pending"));
    let (ended, _, waits) = type_code(&fake.config()).await;
    assert_eq!(ended.unwrap_err().kind(), Kind::CodeExpired);
    assert_eq!(waits, [5, 5, 2]);
}

#[tokio::test]
async fn a_cancelled_code_stops_the_polling() {
    let fake = FakeServices::start().await;
    let config = fake.config();
    let cancel = never();
    // The code is on screen: the next thing would be the first wait.
    let show = |_: &msa::DeviceCode| cancel.cancel();
    let ended = msa::device_code_sign_in(&config, show, &cancel).await;
    assert_eq!(ended.unwrap_err().kind(), Kind::Cancelled);
    assert_eq!(fake.asked(), [Call::DeviceCode]);
}

// The steps after Microsoft, through a refresh

/// Refreshes with one answer gone wrong. Fails unless the chain stops right there and the error
/// hides everything.
async fn refused(fake: &FakeServices, call: Call, trouble: Trouble) -> Kind {
    let before = fake.asked().len();
    fake.plan(call, trouble);
    let refreshed = chain::refresh(&fake.config(), &fake.refresh_token()).await;
    // Microsoft's new token comes back although a later step failed.
    assert_eq!(refreshed.refresh_token.is_some(), call != Call::Token);
    assert_hides(fake, &format!("{refreshed:?}"));
    let err = refreshed.result.unwrap_err();
    let kind = err.kind();
    let stop = REST.iter().position(|step| *step == call).unwrap();
    assert_eq!(fake.asked()[before..], REST[..=stop]);
    if let Kind::Xbox { code, .. } = kind {
        let text = err.to_string();
        assert!(text.ends_with(&format!("(Xbox error {code})")), "{text}");
    }
    assert_hides(fake, &printed(err));
    kind
}

#[tokio::test]
async fn a_refresh_signs_in_again_with_a_new_refresh_token() {
    let fake = FakeServices::start().await;
    let config = fake.config();
    let old = fake.refresh_token();
    let first = chain::refresh(&config, &old).await;
    let first_token = first.refresh_token.unwrap();
    assert!(first_token != old);
    let first = first.result.unwrap();
    assert_eq!(first.refresh_token, first_token);

    let second = chain::refresh(&config, &first_token).await.result.unwrap();
    assert!(second.refresh_token != first_token);
    assert!(second.minecraft_token != first.minecraft_token);
    assert_eq!(fake.asked(), [REST, REST].concat());
    assert_eq!(Some(second.client_id), config.client_id);

    let unknown = chain::refresh(&config, &Secret::new("revoked")).await;
    assert_eq!(unknown.refresh_token, None);
    assert_eq!(unknown.result.unwrap_err().kind(), Kind::SignInAgain);
}

#[tokio::test]
async fn a_new_refresh_token_works_even_when_xbox_was_down() {
    let fake = FakeServices::start().await;
    let config = fake.config();
    fake.plan(Call::XboxUser, Trouble::Status(500));
    let failed = chain::refresh(&config, &fake.refresh_token()).await;
    assert_eq!(failed.result.unwrap_err().kind(), Kind::ServiceDown);
    let saved = failed.refresh_token.unwrap();
    let again = chain::refresh(&config, &saved).await;
    assert_eq!(again.result.unwrap().profile.name, PLAYER_NAME);
}

#[tokio::test]
async fn an_answer_without_a_refresh_token_keeps_the_saved_one() {
    let fake = FakeServices::start().await;
    let config = fake.config();
    let saved = fake.refresh_token();
    fake.plan(Call::Token, Trouble::NoRefreshToken);
    let refreshed = chain::refresh(&config, &saved).await;
    assert_eq!(refreshed.refresh_token, None);
    assert_eq!(refreshed.result.unwrap().refresh_token, saved);

    // A first sign-in has none to keep.
    fake.plan(Call::Token, Trouble::NoRefreshToken);
    let (ended, ..) = type_code(&config).await;
    assert_eq!(ended.unwrap_err().kind(), Kind::Protocol);
}

#[tokio::test]
async fn both_login_pairs_work() {
    let fake = FakeServices::start().await;
    for login_api in [LoginApi::Launcher, LoginApi::Xbox] {
        // The fake refuses one pair's token at the other pair's ownership call.
        let config = ChainConfig {
            login_api,
            ..fake.config()
        };
        let token = fake.refresh_token();
        // In a task, as a launch job runs it: the future has to be `Send`.
        let refresh = async move { chain::refresh(&config, &token).await };
        let refreshed = tokio::spawn(refresh).await.unwrap();
        let token = refreshed.result.unwrap().minecraft_token;
        let from_the_wiki = token.expose().starts_with("fake-minecraft-wiki-");
        assert_eq!(from_the_wiki, login_api == LoginApi::Xbox);
    }
}

#[tokio::test]
async fn every_xbox_code_has_its_reason() {
    let fake = FakeServices::start().await;
    for (code, refusal) in [
        (2148916227, XboxRefusal::Banned),
        (2148916229, XboxRefusal::ParentalControls),
        (2148916233, XboxRefusal::NoXboxProfile),
        (2148916234, XboxRefusal::TermsNotAccepted),
        (2148916235, XboxRefusal::CountryNotSupported),
        (2148916236, XboxRefusal::ProofOfAge),
        (2148916237, XboxRefusal::ProofOfAgeOrPlaytime),
        (2148916238, XboxRefusal::ChildWithoutFamily),
        (2148916262, XboxRefusal::InvalidRequest),
        (2148916299, XboxRefusal::Other),
    ] {
        let kind = refused(&fake, Call::Xsts, Trouble::XErr(code)).await;
        assert_eq!(kind, Kind::Xbox { refusal, code });
    }
}

#[tokio::test]
async fn each_refusal_has_its_kind_and_stops_the_chain() {
    let fake = FakeServices::start().await;
    for (call, trouble, kind) in [
        (
            Call::Token,
            Trouble::OAuth("invalid_grant"),
            Kind::SignInAgain,
        ),
        (
            Call::Token,
            Trouble::OAuth("interaction_required"),
            Kind::SignInAgain,
        ),
        (
            Call::Token,
            Trouble::OAuth("invalid_client"),
            Kind::AppNotRegistered,
        ),
        (
            Call::Token,
            Trouble::OAuth("temporarily_unavailable"),
            Kind::ServiceDown,
        ),
        (Call::Token, Trouble::OAuth("invalid_scope"), Kind::Protocol),
        (Call::Xsts, Trouble::OtherUserHash, Kind::Protocol),
        (Call::Login, Trouble::AppNotApproved, Kind::AppNotApproved),
        (Call::Login, Trouble::Status(403), Kind::Protocol),
        (Call::Entitlements, Trouble::Owns(&[]), Kind::NotOwned),
        (
            Call::Entitlements,
            Trouble::Owns(&["game_minecraft"]),
            Kind::NotOwned,
        ),
        (Call::Profile, Trouble::Status(404), Kind::NoProfileName),
    ] {
        let name = format!("{call:?} {trouble:?}");
        assert_eq!(refused(&fake, call, trouble).await, kind, "{name}");
    }
    for call in REST {
        assert_eq!(
            refused(&fake, call, Trouble::Status(500)).await,
            Kind::ServiceDown
        );
        assert_eq!(
            refused(&fake, call, Trouble::Status(401)).await,
            Kind::Protocol
        );
        // The JSON parser's own error would quote the token.
        assert_eq!(
            refused(&fake, call, Trouble::BareToken).await,
            Kind::Protocol
        );
    }
}

#[tokio::test]
async fn a_redirect_takes_no_token_elsewhere() {
    let fake = FakeServices::start().await;
    let elsewhere = FakeServices::start().await;
    // Not a strict mock: that one refuses every other server by itself, and the real ones don't.
    let mut endpoints = Endpoints::live().unwrap();
    let mocked = fake.config().endpoints;
    endpoints.microsoft_login = mocked.microsoft_login;
    endpoints.xbox_user = mocked.xbox_user;
    let config = ChainConfig {
        endpoints,
        ..fake.config()
    };
    for call in [Call::Token, Call::XboxUser] {
        let there = format!("{}/login.microsoftonline.com/", elsewhere.url());
        let there = format!("{there}consumers/oauth2/v2.0/token");
        fake.plan(call, Trouble::Redirect(there));
        let ended = chain::refresh(&config, &fake.refresh_token()).await;
        assert_eq!(ended.result.unwrap_err().kind(), Kind::Protocol);
    }
    assert_eq!(elsewhere.asked(), []);
}

#[tokio::test]
async fn too_many_requests_are_tried_again_three_times_within_a_minute() {
    let busy = |retry_after| Trouble::TooManyRequests { retry_after };
    let limited = Some(Kind::RateLimited);
    for (answers, waited, kind) in [
        (vec![Some(7)], vec![7], None),
        (vec![Some(1); 4], vec![1, 1, 1], limited),
        // Ours are 10, 20 and 40 seconds, and the third would pass the minute.
        (vec![None; 4], vec![10, 20], limited),
        (vec![None, Some(50)], vec![10, 50], None),
        (vec![None, Some(51)], vec![10], limited),
        (vec![Some(61)], vec![], limited),
        (vec![Some(1), Some(u64::MAX)], vec![1], limited),
    ] {
        let fake = FakeServices::start().await;
        for retry_after in &answers {
            fake.plan(Call::Login, busy(*retry_after));
        }
        let config = fake.config();
        let token = fake.refresh_token();
        let (ended, waits) = skipping_waits(chain::refresh(&config, &token)).await;
        let ended = ended.result.err().map(|err| err.kind());
        assert_eq!(ended, kind, "{answers:?}");
        assert_eq!(waits, waited, "{answers:?}");
    }
}

#[tokio::test]
async fn a_server_that_never_answers_is_down_and_no_server_is_offline() {
    let fake = FakeServices::start().await;
    fake.plan(Call::Xsts, Trouble::Stalled);
    let config = fake.config();
    let token = fake.refresh_token();
    let mut sign_in = pin!(chain::refresh(&config, &token));
    while !fake.asked().contains(&Call::Xsts) {
        let turn = Duration::from_millis(1);
        time::timeout(turn, &mut sign_in).await.unwrap_err();
    }
    // The clock now jumps to the HTTP client's own timeout.
    time::pause();
    let start = Instant::now();
    assert_eq!(sign_in.await.result.unwrap_err().kind(), Kind::ServiceDown);
    assert_eq!(start.elapsed().as_secs_f64().round() as u64, 30);
    time::resume();

    // The port was free a moment ago, and nothing listens on it now.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    let config = ChainConfig {
        endpoints: Endpoints::mock(&base).unwrap(),
        ..fake.config()
    };
    let err = chain::refresh(&config, &token).await.result.unwrap_err();
    assert_eq!(err.kind(), Kind::Offline);
    assert_hides(&fake, &printed(err));
}

#[tokio::test]
async fn a_build_without_a_client_id_asks_nobody() {
    let fake = FakeServices::start().await;
    let config = ChainConfig {
        client_id: None,
        ..fake.config()
    };
    let open = |url: &str| panic!("opened {url}");
    let browser = msa::browser_sign_in(&config, open, &never()).await;
    assert_eq!(browser.unwrap_err().kind(), Kind::NotAvailable);
    let (code, shown, _) = type_code(&config).await;
    let err = code.unwrap_err();
    assert_eq!((err.kind(), shown.as_str()), (Kind::NotAvailable, ""));
    let refresh = chain::refresh(&config, &fake.refresh_token()).await;
    assert_eq!(refresh.result.unwrap_err().kind(), Kind::NotAvailable);
    assert_eq!(fake.asked(), []);

    let sentence = "Sign-in isn't available in this build.";
    assert_eq!(CoreError::from(err).sentence(), sentence);
}
