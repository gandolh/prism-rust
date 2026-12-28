//! The one HTTP client. Every request carries the launcher's User-Agent and goes through
//! [`Endpoints::resolve`].

use std::error::Error as StdError;
use std::io;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::header::{
    ETAG, HeaderMap, HeaderName, HeaderValue, IF_MODIFIED_SINCE, IF_NONE_MATCH, LAST_MODIFIED,
    RETRY_AFTER,
};
use reqwest::redirect::Policy;
use reqwest::{Method, RequestBuilder, Response, StatusCode, Url};
use rustls::CertificateError;
use serde::de::DeserializeOwned;

use crate::endpoints::Endpoints;
use crate::error::{Error, ErrorKind};

/// The waits before the second, third and fourth try.
pub(crate) const RETRY_DELAYS: [Duration; 3] = [
    Duration::from_millis(500),
    Duration::from_secs(2),
    Duration::from_secs(8),
];
const LONGEST_RETRY_AFTER: Duration = Duration::from_secs(60);
/// For a `Retry-After` that is a date: the computer's clock may be wrong.
const RETRY_AFTER_A_DATE: Duration = Duration::from_secs(8);

#[derive(Debug, Clone)]
pub struct ClientOptions {
    pub connect_timeout: Duration,
    /// The longest silence, not the longest download.
    pub read_timeout: Duration,
    /// The waits between tries of a single request. The download engine has its own.
    pub retry_delays: Vec<Duration>,
}

impl Default for ClientOptions {
    fn default() -> Self {
        Self {
            connect_timeout: Duration::from_secs(10),
            read_timeout: Duration::from_secs(30),
            retry_delays: RETRY_DELAYS.to_vec(),
        }
    }
}

/// Cheap to clone. Make one and share it: it keeps connections open between requests.
#[derive(Debug, Clone)]
pub struct Client {
    http: reqwest::Client,
    endpoints: Arc<Endpoints>,
    retry_delays: Arc<[Duration]>,
}

/// What [`Client::get_conditional`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Conditional {
    Fresh {
        bytes: Vec<u8>,
        etag: Option<String>,
        last_modified: Option<String>,
    },
    /// The caller's copy is still right.
    NotModified,
}

/// What a refusal stands for, given its status and its body, at a service that says something with one.
/// `None` for one that is only a refusal.
pub(crate) type Instead = fn(StatusCode, &[u8]) -> Option<Vec<u8>>;

/// Why one try of a request failed, and whether another one may work.
#[derive(Debug)]
pub(crate) enum Refusal {
    Again {
        error: Error,
        /// The server's own `Retry-After`.
        after: Option<Duration>,
    },
    Final(Error),
}

impl Client {
    /// `user_agent` comes from [`crate::build_info::user_agent`].
    pub fn new(
        endpoints: Endpoints,
        user_agent: &str,
        options: ClientOptions,
    ) -> Result<Self, Error> {
        let endpoints = Arc::new(endpoints);
        let mut builder = reqwest::Client::builder()
            .user_agent(user_agent)
            .connect_timeout(options.connect_timeout)
            .read_timeout(options.read_timeout);
        if endpoints.is_strict() {
            let allowed = Arc::clone(&endpoints);
            builder = builder.no_proxy().redirect(Policy::custom(move |attempt| {
                if allowed.allows(attempt.url()) {
                    Policy::default().redirect(attempt)
                } else {
                    attempt.error("the redirect leaves the listed endpoints")
                }
            }));
        }
        let http = builder.build().map_err(|err| {
            Error::new(kind_of(&err), "the HTTP client didn't start").with_source(err)
        })?;
        Ok(Self {
            http,
            endpoints,
            retry_delays: options.retry_delays.into(),
        })
    }

    pub fn endpoints(&self) -> &Endpoints {
        &self.endpoints
    }

    /// A request to add headers or a body to. Send it with [`Client::send`]; or with its own `send`
    /// for a single try, and [`kind_of`] for the error.
    pub fn request(&self, method: Method, url: &Url) -> Result<RequestBuilder, Error> {
        Ok(self.http.request(method, self.endpoints.resolve(url)?))
    }

    /// Sends a request, trying again after a network failure, a 5xx or a 429. Every other status
    /// comes back as it is, with its body unread, for callers whose service means something by it.
    pub async fn send(&self, request: RequestBuilder) -> Result<Response, Error> {
        self.retry(&self.retry_delays, || async {
            match request.try_clone() {
                Some(request) => try_send(request).await,
                None => Err(Refusal::Final(Error::new(
                    ErrorKind::Other,
                    "a streamed request body can't be sent again",
                ))),
            }
        })
        .await
    }

    pub async fn get_bytes(&self, url: &Url) -> Result<Vec<u8>, Error> {
        self.retry(&self.retry_delays, || async {
            let request = self.request(Method::GET, url).map_err(Refusal::Final)?;
            read_body(success(try_send(request).await?)?).await
        })
        .await
    }

    /// An answer that isn't the expected JSON is `Corrupted`.
    pub async fn get_json<T: DeserializeOwned>(&self, url: &Url) -> Result<T, Error> {
        let bytes = self.get_bytes(url).await?;
        serde_json::from_slice(&bytes)
            .map_err(|err| Error::new(ErrorKind::Corrupted, url.as_str()).with_source(err))
    }

    /// Asks whether a cached copy is still right. `etag` and `last_modified` are what came with it.
    /// A caller that has a copy hears about a failure after one try, so that it can use the copy at
    /// once; without one this tries as often as [`Client::get_bytes`].
    pub async fn get_conditional(
        &self,
        url: &Url,
        etag: Option<&str>,
        last_modified: Option<&str>,
    ) -> Result<Conditional, Error> {
        self.get_conditional_or(url, etag, last_modified, |_, _| None)
            .await
    }

    /// [`Client::get_conditional`], where a refusal may be an answer.
    pub(crate) async fn get_conditional_or(
        &self,
        url: &Url,
        etag: Option<&str>,
        last_modified: Option<&str>,
        instead: Instead,
    ) -> Result<Conditional, Error> {
        let mut conditions = HeaderMap::new();
        for (name, value) in [(IF_NONE_MATCH, etag), (IF_MODIFIED_SINCE, last_modified)] {
            if let Some(value) = value.and_then(|value| HeaderValue::from_str(value).ok()) {
                conditions.insert(name, value);
            }
        }
        let delays: &[Duration] = if conditions.is_empty() {
            &self.retry_delays
        } else {
            &[]
        };
        self.retry(delays, || async {
            let request = self
                .request(Method::GET, url)
                .map_err(Refusal::Final)?
                .headers(conditions.clone());
            let response = try_send(request).await?;
            if response.status() == StatusCode::NOT_MODIFIED {
                tracing::debug!("{url} hasn't changed (304)");
                return Ok(Conditional::NotModified);
            }
            let status = response.status();
            if !status.is_success() {
                let refused = answered(&response);
                let body = read_body(response).await.unwrap_or_default();
                let bytes = instead(status, &body).ok_or(Refusal::Final(refused))?;
                return Ok(Conditional::Fresh {
                    bytes,
                    etag: None,
                    last_modified: None,
                });
            }
            let header = |name: HeaderName| {
                let value = response.headers().get(name)?;
                value.to_str().ok().map(str::to_owned)
            };
            Ok(Conditional::Fresh {
                etag: header(ETAG),
                last_modified: header(LAST_MODIFIED),
                bytes: read_body(response).await?,
            })
        })
        .await
    }

    /// `once` is no `AsyncFn`: the compiler can't tell that such a one's future is `Send`, and a
    /// job's future has to be.
    async fn retry<T, F: Future<Output = Result<T, Refusal>>>(
        &self,
        delays: &[Duration],
        once: impl Fn() -> F,
    ) -> Result<T, Error> {
        let mut delays = delays.iter();
        loop {
            match (once().await, delays.next()) {
                (Ok(answer), _) => return Ok(answer),
                (Err(Refusal::Again { error, after }), Some(delay)) => {
                    let pause = pause(*delay, after);
                    // Written in place: held across the wait, it would tie the future to one thread.
                    tracing::debug!(error = &error as &dyn StdError, "trying again in {pause:?}");
                    tokio::time::sleep(pause).await;
                }
                (Err(Refusal::Again { error, .. } | Refusal::Final(error)), _) => {
                    return Err(error);
                }
            }
        }
    }
}

/// One try. Every status but 429 and 5xx is an answer.
pub(crate) async fn try_send(request: RequestBuilder) -> Result<Response, Refusal> {
    let response = request.send().await.map_err(network_failure)?;
    let status = response.status();
    if status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error() {
        let after = response
            .headers()
            .get(RETRY_AFTER)
            .filter(|_| status == StatusCode::TOO_MANY_REQUESTS)
            .map(retry_after);
        return Err(Refusal::Again {
            error: answered(&response),
            after,
        });
    }
    Ok(response)
}

/// Turns every status but 2xx into a refusal that another try won't change.
pub(crate) fn success(response: Response) -> Result<Response, Refusal> {
    if response.status().is_success() {
        Ok(response)
    } else {
        Err(Refusal::Final(answered(&response)))
    }
}

/// The refusal for a request, or a body, that broke on the way.
pub(crate) fn network_failure(err: reqwest::Error) -> Refusal {
    let kind = kind_of(&err);
    let url = err.url().map(Url::to_string).unwrap_or_default();
    let error = Error::new(kind, url).with_source(err.without_url());
    if kind == ErrorKind::Offline {
        Refusal::Again { error, after: None }
    } else {
        Refusal::Final(error)
    }
}

/// How long to wait before the next try: what the server asked for, or our delay with up to 20%
/// more, so that parallel downloads don't all come back at once.
pub(crate) fn pause(delay: Duration, after: Option<Duration>) -> Duration {
    after.unwrap_or_else(|| {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |now| now.subsec_nanos());
        delay + delay.mul_f64(0.2 * f64::from(nanos) / 1e9)
    })
}

/// The kind of any failure on the way to a file: the network's, the server's or the disk's.
pub fn kind_of(err: &(dyn StdError + 'static)) -> ErrorKind {
    // First, because a bad certificate also counts as a failed connection.
    if causes(err).any(is_clock_error) {
        return ErrorKind::ClockWrong;
    }
    for cause in causes(err) {
        if let Some(err) = cause.downcast_ref::<Error>() {
            return err.kind();
        }
        // Before the system's error inside it: a refused connection isn't a file error.
        if let Some(err) = cause.downcast_ref::<reqwest::Error>() {
            return if err.is_builder() {
                ErrorKind::Other
            } else if err.is_redirect() || err.is_status() {
                ErrorKind::ServerDown
            } else {
                ErrorKind::Offline
            };
        }
        if let Some(err) = cause.downcast_ref::<io::Error>() {
            return ErrorKind::from_io(err);
        }
    }
    ErrorKind::Other
}

/// The error and everything under it. `io::Error::source()` skips the error it wraps, which is
/// where TLS failures are, so that one is asked for by name.
fn causes<'a>(
    err: &'a (dyn StdError + 'static),
) -> impl Iterator<Item = &'a (dyn StdError + 'static)> {
    std::iter::successors(Some(err), |&err| {
        let wrapped = err
            .downcast_ref::<io::Error>()
            .and_then(io::Error::get_ref)
            .map(|inner| inner as &(dyn StdError + 'static));
        wrapped.or_else(|| err.source())
    })
}

fn is_clock_error(err: &(dyn StdError + 'static)) -> bool {
    matches!(
        err.downcast_ref::<rustls::Error>(),
        Some(rustls::Error::InvalidCertificate(
            CertificateError::Expired
                | CertificateError::ExpiredContext { .. }
                | CertificateError::NotValidYet
                | CertificateError::NotValidYetContext { .. }
        ))
    )
}

fn answered(response: &Response) -> Error {
    Error::new(
        ErrorKind::ServerDown,
        format!("{} answered {}", response.url(), response.status()),
    )
}

fn retry_after(value: &HeaderValue) -> Duration {
    value
        .to_str()
        .ok()
        .and_then(|value| value.trim().parse().ok())
        .map_or(RETRY_AFTER_A_DATE, Duration::from_secs)
        .min(LONGEST_RETRY_AFTER)
}

async fn read_body(mut response: Response) -> Result<Vec<u8>, Refusal> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(network_failure)? {
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use std::fmt;
    use std::net::TcpListener;

    use rustls::pki_types::UnixTime;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, Request, ResponseTemplate};

    use super::*;
    use crate::build_info::user_agent;

    fn quick() -> ClientOptions {
        ClientOptions {
            retry_delays: vec![Duration::from_millis(5); 3],
            ..ClientOptions::default()
        }
    }

    fn client(server: &str) -> Client {
        let endpoints = Endpoints::mock(server).unwrap();
        Client::new(endpoints, &user_agent(None), quick()).unwrap()
    }

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    fn api() -> Url {
        url("https://api.modrinth.com/v2/project/sodium")
    }

    async fn mount(server: &MockServer, times: u64, response: ResponseTemplate) {
        Mock::given(method("GET"))
            .and(path("/api.modrinth.com/v2/project/sodium"))
            .respond_with(response)
            .up_to_n_times(times)
            .expect(times)
            .mount(server)
            .await;
    }

    #[tokio::test]
    async fn every_request_names_the_launcher() {
        let server = MockServer::start().await;
        let bare = concat!("PrismRust/", env!("CARGO_PKG_VERSION"));
        let with_contact = format!("{bare} (+https://example.org/launcher)");
        for (contact, sent) in [
            (None, bare),
            (Some("https://example.org/launcher"), with_contact.as_str()),
        ] {
            let _seen = Mock::given(header("user-agent", sent))
                .respond_with(ResponseTemplate::new(200))
                .expect(1)
                .mount_as_scoped(&server)
                .await;
            let endpoints = Endpoints::mock(&server.uri()).unwrap();
            let client = Client::new(endpoints, &user_agent(contact), quick()).unwrap();
            client.get_bytes(&api()).await.unwrap();
        }
    }

    #[tokio::test]
    async fn a_busy_server_is_asked_again() {
        let server = MockServer::start().await;
        mount(&server, 2, ResponseTemplate::new(503)).await;
        mount(
            &server,
            1,
            ResponseTemplate::new(200).set_body_string(r#"{"slug":"sodium"}"#),
        )
        .await;
        let project: serde_json::Value = client(&server.uri()).get_json(&api()).await.unwrap();
        assert_eq!(project["slug"], "sodium");
    }

    #[tokio::test]
    async fn a_server_that_stays_broken_is_down_and_the_error_names_the_url() {
        let server = MockServer::start().await;
        mount(&server, 4, ResponseTemplate::new(500)).await;
        let err = client(&server.uri()).get_bytes(&api()).await.unwrap_err();
        assert_eq!(err.kind(), ErrorKind::ServerDown);
        assert_eq!(
            err.to_string(),
            format!(
                "{}/api.modrinth.com/v2/project/sodium answered 500 Internal Server Error",
                server.uri()
            )
        );
    }

    #[tokio::test]
    async fn a_missing_page_is_not_asked_for_twice() {
        let server = MockServer::start().await;
        mount(
            &server,
            2,
            ResponseTemplate::new(404).set_body_string("no such project"),
        )
        .await;
        let client = client(&server.uri());
        let err = client.get_bytes(&api()).await.unwrap_err();
        assert_eq!(err.kind(), ErrorKind::ServerDown);

        // `send` leaves the meaning of the status to its caller.
        let request = client.request(Method::GET, &api()).unwrap();
        let response = client.send(request).await.unwrap();
        assert_eq!(response.status(), 404);
        assert_eq!(response.text().await.unwrap(), "no such project");
    }

    #[tokio::test]
    async fn an_answer_that_is_not_json_is_damaged() {
        let server = MockServer::start().await;
        let sign_in_page = ResponseTemplate::new(200).set_body_string("<html>Hotel wifi</html>");
        mount(&server, 1, sign_in_page).await;
        let answer: Result<serde_json::Value, Error> = client(&server.uri()).get_json(&api()).await;
        assert_eq!(answer.unwrap_err().kind(), ErrorKind::Corrupted);
    }

    #[tokio::test]
    async fn a_cached_copy_is_checked_with_its_etag_and_date() {
        let server = MockServer::start().await;
        let date = "Tue, 01 Dec 2026 10:00:00 GMT";
        let first = ResponseTemplate::new(200)
            .insert_header("etag", "\"v1\"")
            .insert_header("last-modified", date)
            .set_body_string("[]");
        mount(&server, 1, first).await;
        Mock::given(header("if-none-match", "\"v1\""))
            // Not `header`, which takes a comma for a list.
            .and(move |request: &Request| request.headers["if-modified-since"] == date)
            .respond_with(ResponseTemplate::new(304))
            .expect(1)
            .mount(&server)
            .await;

        let client = client(&server.uri());
        assert_eq!(
            client.get_conditional(&api(), None, None).await.unwrap(),
            Conditional::Fresh {
                bytes: b"[]".to_vec(),
                etag: Some("\"v1\"".to_owned()),
                last_modified: Some(date.to_owned()),
            }
        );
        let again = client
            .get_conditional(&api(), Some("\"v1\""), Some(date))
            .await;
        assert_eq!(again.unwrap(), Conditional::NotModified);
    }

    #[tokio::test]
    async fn only_a_caller_with_no_copy_waits_for_more_tries() {
        let server = MockServer::start().await;
        mount(&server, 5, ResponseTemplate::new(502)).await;
        let client = client(&server.uri());
        let with_copy = client.get_conditional(&api(), Some("\"v1\""), None).await;
        assert_eq!(with_copy.unwrap_err().kind(), ErrorKind::ServerDown);
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
        client
            .get_conditional(&api(), None, None)
            .await
            .unwrap_err();
        assert_eq!(server.received_requests().await.unwrap().len(), 5);
    }

    #[tokio::test]
    async fn a_mocked_client_never_leaves_the_mock() {
        let server = MockServer::start().await;
        let client = client(&server.uri());
        let unlisted = client.get_bytes(&url("https://example.org/mod.jar")).await;
        assert_eq!(unlisted.unwrap_err().kind(), ErrorKind::Other);

        let away = ResponseTemplate::new(302).insert_header("location", "https://example.org/");
        mount(&server, 1, away).await;
        client.get_bytes(&api()).await.unwrap_err();
    }

    #[tokio::test]
    async fn a_refused_connection_is_offline() {
        // The port was free a moment ago, and nothing listens on it now.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        drop(listener);
        let err = client(&base).get_bytes(&api()).await.unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Offline);
    }

    #[test]
    fn retry_after_takes_seconds_up_to_a_minute_and_guesses_at_dates() {
        let wait = |value| retry_after(&HeaderValue::from_static(value));
        assert_eq!(wait("7"), Duration::from_secs(7));
        assert_eq!(wait("600"), Duration::from_secs(60));
        let date = wait("Wed, 23 Dec 2026 07:28:00 GMT");
        assert_eq!(date, Duration::from_secs(8));
    }

    #[test]
    fn our_own_waits_grow_by_a_fifth_at_most() {
        let ours = pause(Duration::from_secs(10), None);
        assert!((10.0..=12.0).contains(&ours.as_secs_f64()), "{ours:?}");
        let theirs = pause(Duration::from_secs(10), Some(Duration::from_secs(1)));
        assert_eq!(theirs, Duration::from_secs(1));
    }

    /// Stands in for the layers reqwest and hyper put around a failed handshake.
    #[derive(Debug)]
    struct Outer(Box<dyn StdError + Send + Sync>);

    impl fmt::Display for Outer {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("the connection failed")
        }
    }

    impl StdError for Outer {
        fn source(&self) -> Option<&(dyn StdError + 'static)> {
            Some(&*self.0)
        }
    }

    #[test]
    fn a_certificate_out_of_its_dates_means_the_clock_is_wrong() {
        let as_tls = |err: CertificateError| rustls::Error::InvalidCertificate(err);
        let in_io = |err: CertificateError| {
            Outer(io::Error::new(io::ErrorKind::InvalidData, as_tls(err)).into())
        };
        let day = |days: u64| UnixTime::since_unix_epoch(Duration::from_secs(days * 86_400));

        assert_eq!(
            kind_of(&in_io(CertificateError::Expired)),
            ErrorKind::ClockWrong
        );
        let too_early = CertificateError::NotValidYetContext {
            time: day(1),
            not_before: day(20_000),
        };
        assert_eq!(kind_of(&in_io(too_early)), ErrorKind::ClockWrong);
        let bare = Outer(as_tls(CertificateError::Expired).into());
        assert_eq!(kind_of(&bare), ErrorKind::ClockWrong);

        let stranger = in_io(CertificateError::UnknownIssuer);
        assert_ne!(kind_of(&stranger), ErrorKind::ClockWrong);
    }

    #[test]
    fn a_file_error_keeps_its_kind_wherever_it_is() {
        let full = || io::Error::from(io::ErrorKind::StorageFull);
        assert_eq!(kind_of(&full()), ErrorKind::DiskFull);
        assert_eq!(kind_of(&Outer(full().into())), ErrorKind::DiskFull);
        let ours = Error::new(ErrorKind::FileInUse, "mods/sodium.jar");
        assert_eq!(kind_of(&Outer(ours.into())), ErrorKind::FileInUse);
    }
}
