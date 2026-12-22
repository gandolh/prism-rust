//! The first step, Microsoft's OAuth: the browser with PKCE, a device code, or a refresh token.

use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use reqwest::Url;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::time::{Instant, timeout, timeout_at};
use tokio_util::sync::CancellationToken;

use super::http::{Reply, Services, url, wait};
use super::loopback::Loopback;
use super::{ChainConfig, Error, Kind, Secret, random};

/// Personal accounts only: `XboxLive.signin` works in no other tenant.
const TENANT: &str = "consumers/oauth2/v2.0/";
const BROWSER_PATIENCE: Duration = Duration::from_secs(10 * 60);
/// RFC 8628, sections 3.2 and 3.5.
const DEFAULT_INTERVAL: u32 = 5;
const SLOW_DOWN: Duration = Duration::from_secs(5);
/// Everything else a form holds is taken out of an error's text.
const PLAIN_FIELDS: [&str; 3] = ["grant_type", "scope", "redirect_uri"];

/// What Microsoft gives for a finished sign-in. [`super::chain::finish`] turns it into a Minecraft
/// one.
#[derive(Debug, Clone)]
pub struct MicrosoftTokens {
    pub access_token: Secret,
    pub refresh_token: Secret,
}

/// What the player needs to sign in on any device. The code is for their eyes: don't log it.
pub struct DeviceCode {
    pub user_code: String,
    pub verification_uri: String,
    /// Microsoft's own instruction, with the address and the code in it.
    pub message: String,
    pub expires_in: Duration,
}

#[derive(Deserialize)]
struct DeviceReply {
    device_code: Secret,
    user_code: String,
    verification_uri: String,
    message: String,
    expires_in: u32,
    interval: Option<u32>,
}

#[derive(Deserialize)]
struct TokenReply {
    access_token: Secret,
    refresh_token: Option<Secret>,
}

/// An OAuth error, from a reply's body or the browser's redirect.
#[derive(Deserialize)]
struct Refusal {
    error: String,
    #[serde(default)]
    error_description: String,
}

/// Signs in through the browser. `open_url` gets the address to open there, once this computer
/// listens for the answer. The address holds the client ID: don't log it.
///
/// Waits 10 minutes for the player. The port is free again when this returns or is dropped.
pub async fn browser_sign_in(
    config: &ChainConfig,
    open_url: impl FnOnce(&str),
    cancel: &CancellationToken,
) -> Result<MicrosoftTokens, Error> {
    unless_cancelled(cancel, async {
        let services = Services::new(config)?;
        let verifier = random_text()?;
        let state = random_text()?;
        let listener = Loopback::bind().await.map_err(|err| {
            let detail = "this computer can't listen for the browser's answer";
            Error::new(Kind::NoListener, detail).with_source(err)
        })?;
        let redirect_uri = listener.redirect_uri();

        let mut page = microsoft(config, "authorize")?;
        page.query_pairs_mut().extend_pairs([
            ("client_id", services.client_id.expose()),
            ("response_type", "code"),
            ("redirect_uri", &redirect_uri),
            ("response_mode", "query"),
            ("scope", &config.scope),
            ("state", state.expose()),
            ("code_challenge", &challenge(verifier.expose())),
            ("code_challenge_method", "S256"),
            // Without it the browser signs in the account it knows, and a second one can't be added.
            ("prompt", "select_account"),
        ]);
        open_url(page.as_str());

        let redirect = timeout(BROWSER_PATIENCE, listener.redirect()).await;
        let redirect = redirect.map_err(|_| {
            Error::new(
                Kind::CodeExpired,
                "the browser didn't come back in 10 minutes",
            )
        })?;
        let code = code_in(&redirect, &state, services.client_id)?;
        let form = [
            ("client_id", services.client_id.expose()),
            ("grant_type", "authorization_code"),
            ("code", code.expose()),
            ("redirect_uri", &redirect_uri),
            ("code_verifier", verifier.expose()),
            ("scope", &config.scope),
        ];
        let reply = services.ask(&form).await?.map_err(Refusal::into_error)?;
        reply.into_tokens()
    })
    .await
}

/// Signs in with a code the player types on Microsoft's page, on this computer or another.
/// `show_code` gets it.
pub async fn device_code_sign_in(
    config: &ChainConfig,
    show_code: impl FnOnce(&DeviceCode),
    cancel: &CancellationToken,
) -> Result<MicrosoftTokens, Error> {
    unless_cancelled(cancel, async {
        let services = Services::new(config)?;
        let address = microsoft(config, "devicecode")?;
        let form = [
            ("client_id", services.client_id.expose()),
            ("scope", &config.scope),
        ];
        let reply = services.post_form("Microsoft's device code", address, &form);
        let reply = refused(reply.await?, &form)?.map_err(Refusal::into_error)?;
        let reply: DeviceReply = reply.read()?;
        let code = DeviceCode {
            user_code: reply.user_code,
            verification_uri: reply.verification_uri,
            message: reply.message,
            expires_in: Duration::from_secs(reply.expires_in.into()),
        };
        let expires = Instant::now() + code.expires_in;
        show_code(&code);

        let interval = Duration::from_secs(reply.interval.unwrap_or(DEFAULT_INTERVAL).into());
        let polled = timeout_at(expires, services.poll(&reply.device_code, interval)).await;
        polled.unwrap_or_else(|_| {
            let detail = "nobody typed the code before it expired";
            Err(Error::new(Kind::CodeExpired, detail))
        })
    })
    .await
}

/// Trades a refresh token for an access token and, nearly always, a new refresh token. OAuth lets
/// the server leave that one out: the old one then stays in use.
pub(super) async fn refresh(
    services: &Services<'_>,
    refresh_token: &Secret,
) -> Result<(Secret, Option<Secret>), Error> {
    let form = [
        ("client_id", services.client_id.expose()),
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh_token.expose()),
        ("scope", &services.config.scope),
    ];
    let reply = services.ask(&form).await?.map_err(Refusal::into_error)?;
    Ok((reply.access_token, reply.refresh_token))
}

impl Services<'_> {
    /// Posts to the token endpoint. The inner error is an OAuth one, which polling reads.
    async fn ask(&self, form: &[(&str, &str)]) -> Result<Result<TokenReply, Refusal>, Error> {
        let address = microsoft(self.config, "token")?;
        let reply = self.post_form("the Microsoft token", address, form).await?;
        match refused(reply, form)? {
            Ok(reply) => reply.read().map(Ok),
            Err(refusal) => Ok(Err(refusal)),
        }
    }

    /// Asks whether the player has typed the code, until there is an answer.
    async fn poll(&self, code: &Secret, mut interval: Duration) -> Result<MicrosoftTokens, Error> {
        let form = [
            ("client_id", self.client_id.expose()),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ("device_code", code.expose()),
        ];
        loop {
            wait(interval, "the player is signing in on Microsoft's page").await;
            match self.ask(&form).await {
                Ok(Ok(reply)) => return reply.into_tokens(),
                Ok(Err(refusal)) => match refusal.error.as_str() {
                    "authorization_pending" => {}
                    "slow_down" => interval += SLOW_DOWN,
                    _ => return Err(refusal.into_error()),
                },
                // The code is still good. RFC 8628 has a client that got no answer ask half as
                // often.
                Err(err) if matches!(err.kind(), Kind::ServiceDown | Kind::Offline) => {
                    tracing::warn!("{err}; asking again");
                    interval *= 2;
                }
                Err(err) => return Err(err),
            }
        }
    }
}

impl TokenReply {
    /// For a first sign-in, which has no older refresh token to fall back on.
    fn into_tokens(self) -> Result<MicrosoftTokens, Error> {
        let refresh_token = self.refresh_token.ok_or_else(|| {
            let detail = "the Microsoft token: it came without a refresh token, \
                          so the scope may be wrong";
            Error::new(Kind::Protocol, detail)
        })?;
        Ok(MicrosoftTokens {
            access_token: self.access_token,
            refresh_token,
        })
    }
}

impl Refusal {
    /// The kinds follow Microsoft's error tables for the authorize and token endpoints and for the
    /// device code flow.
    fn into_error(self) -> Error {
        let kind = match self.error.as_str() {
            "invalid_client" | "unauthorized_client" => Kind::AppNotRegistered,
            "access_denied" => Kind::Cancelled,
            "authorization_declined" => Kind::Declined,
            "expired_token" => Kind::CodeExpired,
            "invalid_grant" | "interaction_required" | "consent_required" => Kind::SignInAgain,
            "server_error" | "temporarily_unavailable" => Kind::ServiceDown,
            _ => Kind::Protocol,
        };
        let Self {
            error,
            error_description,
        } = self;
        Error::new(
            kind,
            format!("Microsoft refused: {error}. {error_description}"),
        )
    }

    /// Takes out what was sent. Microsoft repeats the client ID in its descriptions.
    fn without(mut self, sent: &[&str]) -> Self {
        for value in sent.iter().filter(|value| !value.is_empty()) {
            self.error = redact(&self.error, value);
            self.error_description = redact(&self.error_description, value);
        }
        self
    }
}

/// `value` is found in either case. Lowercasing ASCII moves no byte, so what is found in the lower
/// text is at the same place in the real one.
fn redact(text: &str, value: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let mut clean = String::with_capacity(text.len());
    let mut from = 0;
    for (at, found) in lower.match_indices(&value.to_ascii_lowercase()) {
        clean.push_str(&text[from..at]);
        clean.push_str("<redacted>");
        from = at + found.len();
    }
    clean.push_str(&text[from..]);
    clean
}

/// Splits a good reply from an OAuth refusal, whose text is cleaned of what `form` sent. A status
/// without either is an error of its own.
fn refused(reply: Reply, form: &[(&str, &str)]) -> Result<Result<Reply, Refusal>, Error> {
    if reply.status.is_success() {
        return Ok(Ok(reply));
    }
    let refusal: Refusal = reply.json().ok_or_else(|| reply.unexpected())?;
    let hidden = form.iter().filter(|(name, _)| !PLAIN_FIELDS.contains(name));
    let hidden: Vec<&str> = hidden.map(|(_, value)| *value).collect();
    Ok(Err(refusal.without(&hidden)))
}

/// The code the browser brought. The `state` comes first: without the right one, once, the request
/// is somebody else's, whatever it says.
fn code_in(redirect: &Url, state: &Secret, client_id: &Secret) -> Result<Secret, Error> {
    let only = |name: &str| {
        let mut values = redirect.query_pairs().filter(|(key, _)| key == name);
        match (values.next(), values.next()) {
            (Some((_, value)), None) => Some(value.into_owned()),
            _ => None,
        }
    };
    if only("state").as_deref() != Some(state.expose()) {
        let detail = "the browser brought an answer that isn't for this sign-in";
        return Err(Error::new(Kind::Protocol, detail));
    }
    if let Some(error) = only("error") {
        let refusal = Refusal {
            error,
            error_description: only("error_description").unwrap_or_default(),
        };
        return Err(refusal.without(&[client_id.expose()]).into_error());
    }
    let code = only("code").filter(|code| !code.is_empty());
    code.map(Secret::new)
        .ok_or_else(|| Error::new(Kind::Protocol, "the browser came back without a code"))
}

fn microsoft(config: &ChainConfig, call: &str) -> Result<Url, Error> {
    url(
        &config.endpoints.microsoft_login,
        &format!("{TENANT}{call}"),
    )
}

/// 32 random bytes as 43 characters, the shortest verifier RFC 7636 allows.
fn random_text() -> Result<Secret, Error> {
    Ok(Secret::new(URL_SAFE_NO_PAD.encode(random::<32>()?)))
}

/// PKCE's `S256`.
fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier))
}

/// Runs a sign-in until it ends or the caller cancels. Dropping it closes the listener.
pub(super) async fn unless_cancelled<T>(
    cancel: &CancellationToken,
    sign_in: impl Future<Output = Result<T, Error>>,
) -> Result<T, Error> {
    let ended = cancel.run_until_cancelled(sign_in).await;
    ended.unwrap_or_else(|| Err(Error::new(Kind::Cancelled, "the sign-in was cancelled")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_challenge_is_the_one_in_rfc_7636() {
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn what_was_sent_is_taken_out_in_either_case_and_only_that() {
        assert_eq!(
            redact("Café: app '1A2B' isn't here, 1a2b", "1a2B"),
            "Café: app '<redacted>' isn't here, <redacted>"
        );
        // A part of the replacement itself.
        assert_eq!(redact("read it", "red"), "read it");
        assert_eq!(redact("a red one", "red"), "a <redacted> one");
    }
}
