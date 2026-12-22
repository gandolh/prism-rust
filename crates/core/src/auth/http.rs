//! The calls to the sign-in services: one try each, more only for a 429.

use std::time::Duration;

use reqwest::header::{ACCEPT, CONTENT_TYPE, HeaderMap, RETRY_AFTER};
use reqwest::redirect::Policy;
use reqwest::{RequestBuilder, StatusCode, Url};
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::{ChainConfig, Error, Kind, Secret};
use crate::build_info::{BuildInfo, user_agent};
use crate::net::client::ClientOptions;

// What to do about a 429, in Prism Launcher's numbers.
const MOST_RETRIES: u32 = 3;
const LONGEST_WAIT: Duration = Duration::from_secs(60);
const FIRST_WAIT: Duration = Duration::from_secs(10);

const JSON: &str = "application/json";

pub(super) struct Services<'a> {
    pub config: &'a ChainConfig,
    pub client_id: &'a Secret,
    http: reqwest::Client,
}

/// A service's answer. The body may hold a token, so there is no `Debug`, and the errors made here
/// say nothing of it.
pub(super) struct Reply {
    pub call: &'static str,
    pub status: StatusCode,
    body: Vec<u8>,
}

impl<'a> Services<'a> {
    pub fn new(config: &'a ChainConfig) -> Result<Self, Error> {
        let Some(client_id) = &config.client_id else {
            let detail = "this build has no Microsoft client ID";
            return Err(Error::new(Kind::NotAvailable, detail));
        };
        // Not `net::client::Client`: that one follows redirects, and a 307 or 308 would hand the
        // token in a request's body to whatever server it names.
        let options = ClientOptions::default();
        let mut builder = reqwest::Client::builder()
            .user_agent(user_agent(BuildInfo::current().ua_contact))
            .connect_timeout(options.connect_timeout)
            .read_timeout(options.read_timeout)
            .redirect(Policy::none());
        if config.endpoints.is_strict() {
            builder = builder.no_proxy();
        }
        let http = builder.build().map_err(|err| {
            Error::new(Kind::Protocol, "the HTTP client didn't start").with_source(err)
        })?;
        Ok(Self {
            config,
            client_id,
            http,
        })
    }

    pub async fn post_form(
        &self,
        call: &'static str,
        url: Url,
        form: &[(&str, &str)],
    ) -> Result<Reply, Error> {
        self.send(call, self.http.post(url).form(form)).await
    }

    pub async fn post_json(
        &self,
        call: &'static str,
        url: Url,
        headers: HeaderMap,
        body: &Value,
    ) -> Result<Reply, Error> {
        let request = self.http.post(url).headers(headers);
        let request = request.header(CONTENT_TYPE, JSON).body(body.to_string());
        self.send(call, request).await
    }

    pub async fn get(&self, call: &'static str, url: Url, bearer: &Secret) -> Result<Reply, Error> {
        let request = self.http.get(url).bearer_auth(bearer.expose());
        self.send(call, request).await
    }

    /// Every status but 429 and 5xx is an answer.
    async fn send(&self, call: &'static str, request: RequestBuilder) -> Result<Reply, Error> {
        let request = request.header(ACCEPT, JSON).build();
        let request = request.map_err(|err| Error::network(call, err))?;
        let mut own_wait = FIRST_WAIT;
        let mut waited = Duration::ZERO;
        let mut retries = 0;
        loop {
            let Some(copy) = request.try_clone() else {
                let detail = format!("{call}: the request can't be sent twice");
                return Err(Error::new(Kind::Protocol, detail));
            };
            let answer = self.http.execute(copy).await;
            let response = answer.map_err(|err| Error::network(call, err))?;
            let status = response.status();
            if status == StatusCode::TOO_MANY_REQUESTS {
                let pause = retry_after(response.headers()).unwrap_or(own_wait);
                if retries == MOST_RETRIES || pause > LONGEST_WAIT.saturating_sub(waited) {
                    let detail = format!("{call}: too many requests, {retries} tries later too");
                    return Err(Error::new(Kind::RateLimited, detail));
                }
                wait(pause, "too many requests").await;
                retries += 1;
                waited += pause;
                own_wait *= 2;
                continue;
            }
            if status.is_server_error() {
                let detail = format!("{call}: the server answered {status}");
                return Err(Error::new(Kind::ServiceDown, detail));
            }
            let body = response.bytes().await;
            let body = body.map_err(|err| Error::network(call, err))?.to_vec();
            return Ok(Reply { call, status, body });
        }
    }
}

impl Reply {
    /// The body, when it is JSON of this shape.
    pub fn json<T: DeserializeOwned>(&self) -> Option<T> {
        serde_json::from_slice(&self.body).ok()
    }

    /// The body of a good answer.
    pub fn read<T: DeserializeOwned>(&self) -> Result<T, Error> {
        if !self.status.is_success() {
            return Err(self.unexpected());
        }
        // The parser's own error quotes the value it stumbled on, which can be a token.
        serde_json::from_slice(&self.body).map_err(|err| {
            let (line, column) = (err.line(), err.column());
            self.protocol(format!("not the JSON expected, at {line}:{column}"))
        })
    }

    pub fn body_contains(&self, text: &str) -> bool {
        String::from_utf8_lossy(&self.body).contains(text)
    }

    /// The error for a status that means nothing here.
    pub fn unexpected(&self) -> Error {
        self.protocol(format!("the server answered {}", self.status))
    }

    pub fn protocol(&self, detail: impl std::fmt::Display) -> Error {
        Error::new(Kind::Protocol, format!("{}: {detail}", self.call))
    }
}

/// Every pause of a sign-in goes through here, so that the log says why it takes long.
pub(super) async fn wait(pause: Duration, why: &str) {
    tracing::debug!(
        seconds = pause.as_secs(),
        "waiting before the next try: {why}"
    );
    tokio::time::sleep(pause).await;
}

/// `base` is one of [`crate::endpoints::Endpoints`]' own, which any path can follow.
pub(super) fn url(base: &Url, path: &str) -> Result<Url, Error> {
    let joined = base.join(path);
    joined.map_err(|err| Error::new(Kind::Protocol, path).with_source(err))
}

/// The seconds a server asks for. A date counts as nothing asked: this computer's clock may be
/// wrong.
fn retry_after(headers: &HeaderMap) -> Option<Duration> {
    let seconds = headers
        .get(RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim()
        .parse()
        .ok()?;
    Some(Duration::from_secs(seconds))
}
