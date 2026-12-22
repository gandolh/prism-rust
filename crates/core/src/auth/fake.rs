//! A stand-in for the sign-in services, for tests alone. It answers all six steps on one server,
//! checks what each request must hold, and fails on request.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use reqwest::Url;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

use super::{ChainConfig, SCOPE, Secret};
use crate::endpoints::Endpoints;

pub const CLIENT_ID: &str = "00c0ffee-FA4E-4c11-8ea7-0123456789ab";
pub const PLAYER_NAME: &str = "FakeSteve";
/// As the profile call writes it, without dashes.
pub const PLAYER_ID: &str = "fa4e57e5e0004000800000c0ffee0013";
pub const USER_CODE: &str = "FAKE2468";
const USER_HASH: &str = "2535400000fakeuhs";
const OTHER_USER_HASH: &str = "2535499999otheruhs";

/// The calls it answers. `Authorize` is the browser's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Call {
    Authorize,
    DeviceCode,
    Token,
    XboxUser,
    Xsts,
    Login,
    Entitlements,
    Profile,
}

/// An answer other than the usual one.
#[derive(Debug, Clone)]
pub enum Trouble {
    /// An OAuth error, with a description that repeats the whole request, as Microsoft's repeats
    /// the client ID.
    OAuth(&'static str),
    XErr(u64),
    OtherUserHash,
    /// The Minecraft login's 403 before Mojang's approval.
    AppNotApproved,
    /// The names in the entitlements.
    Owns(&'static [&'static str]),
    Status(u16),
    TooManyRequests {
        retry_after: Option<u64>,
    },
    /// The usual answer, an hour late.
    Stalled,
    /// The token as the whole answer, where an object belongs.
    BareToken,
    /// A 307 to this address.
    Redirect(String),
    NoRefreshToken,
    /// A device code with other times, in seconds.
    CodeTimes {
        expires_in: u64,
        interval: u64,
    },
}

#[derive(Default)]
struct State {
    asked: Vec<Call>,
    planned: Vec<(Call, VecDeque<Trouble>)>,
    /// Each sign-in through the browser: its code, its challenge and its redirect URI.
    browsers: Vec<[String; 3]>,
    /// Everything that no output may show.
    issued: Vec<String>,
}

/// One server for one test. It answers as the real services do for an account that owns the game.
pub struct FakeServices {
    server: MockServer,
    state: Arc<Mutex<State>>,
}

impl FakeServices {
    pub async fn start() -> Self {
        let server = MockServer::start().await;
        let state = Arc::new(Mutex::new(State::default()));
        let shared = Arc::clone(&state);
        Mock::given(any())
            .respond_with(move |request: &Request| answer(&mut lock(&shared), request))
            .mount(&server)
            .await;
        Self { server, state }
    }

    /// For the dev CLI's `--services`.
    pub fn url(&self) -> String {
        self.server.uri()
    }

    pub fn config(&self) -> ChainConfig {
        let endpoints = Endpoints::mock(&self.url());
        let endpoints = endpoints.unwrap_or_else(|err| panic!("{err}"));
        ChainConfig::new(Some(CLIENT_ID), endpoints)
    }

    /// The refresh token of an earlier sign-in.
    pub fn refresh_token(&self) -> Secret {
        Secret::new(lock(&self.state).issue("refresh"))
    }

    /// Answers the next `call` with `trouble`. Several for one call come in the order they were
    /// planned; after them it answers as usual.
    pub fn plan(&self, call: Call, trouble: Trouble) {
        let mut state = lock(&self.state);
        match state
            .planned
            .iter_mut()
            .find(|(planned, _)| *planned == call)
        {
            Some((_, troubles)) => troubles.push_back(trouble),
            None => state.planned.push((call, VecDeque::from([trouble]))),
        }
    }

    /// The calls so far, in order.
    pub fn asked(&self) -> Vec<Call> {
        lock(&self.state).asked.clone()
    }

    /// Whatever must not show up in a log, an error or on a screen: the client ID, and every token
    /// and code handed out or received so far.
    pub fn secrets(&self) -> Vec<String> {
        let mut secrets = lock(&self.state).issued.clone();
        secrets.extend([CLIENT_ID, USER_HASH, OTHER_USER_HASH].map(str::to_owned));
        secrets
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl State {
    fn issue(&mut self, kind: &str) -> String {
        let token = format!("fake-{kind}-{}-keep-me-secret", self.issued.len());
        self.issued.push(token.clone());
        token
    }

    /// Whether this is a token of this kind that was handed out here.
    fn knows(&self, kind: &str, token: &str) -> bool {
        token.starts_with(&format!("fake-{kind}-")) && self.issued.iter().any(|it| it == token)
    }

    fn next_trouble(&mut self, call: Call) -> Option<Trouble> {
        let (_, troubles) = self
            .planned
            .iter_mut()
            .find(|(planned, _)| *planned == call)?;
        troubles.pop_front()
    }
}

/// What the request asks for, and the login pair it belongs to.
fn call_of(request: &Request) -> Option<(Call, &'static str)> {
    let microsoft = "/login.microsoftonline.com/consumers/oauth2/v2.0/";
    let minecraft = "/api.minecraftservices.com/";
    let path = request.url.path();
    let call = if let Some(path) = path.strip_prefix(microsoft) {
        match (request.method.as_str(), path) {
            ("GET", "authorize") => (Call::Authorize, ""),
            ("POST", "devicecode") => (Call::DeviceCode, ""),
            ("POST", "token") => (Call::Token, ""),
            _ => return None,
        }
    } else if let Some(path) = path.strip_prefix(minecraft) {
        match (request.method.as_str(), path) {
            ("POST", "launcher/login") => (Call::Login, "launcher"),
            ("POST", "authentication/login_with_xbox") => (Call::Login, "wiki"),
            ("GET", "entitlements/license") => (Call::Entitlements, "launcher"),
            ("GET", "entitlements/mcstore") => (Call::Entitlements, "wiki"),
            ("GET", "minecraft/profile") => (Call::Profile, ""),
            _ => return None,
        }
    } else {
        match (request.method.as_str(), path) {
            ("POST", "/user.auth.xboxlive.com/user/authenticate") => (Call::XboxUser, ""),
            ("POST", "/xsts.auth.xboxlive.com/xsts/authorize") => (Call::Xsts, ""),
            _ => return None,
        }
    };
    Some(call)
}

fn answer(state: &mut State, request: &Request) -> ResponseTemplate {
    let Some((call, pair)) = call_of(request) else {
        return ResponseTemplate::new(404);
    };
    state.asked.push(call);
    let agent = request.headers.get("user-agent");
    let ours = agent.is_some_and(|it| it.as_bytes().starts_with(b"PrismRust/"));
    if !ours && call != Call::Authorize {
        return ResponseTemplate::new(403);
    }
    let trouble = state.next_trouble(call);
    match &trouble {
        Some(Trouble::OAuth(error)) => {
            let fields = Fields::of(request);
            state.issued.extend(fields.secrets());
            return oauth_error(error, &format!("AADSTS700016: No to {:?}", fields.0));
        }
        Some(Trouble::XErr(code)) => {
            let page = "https://start.ui.xboxlive.com/";
            let body = json!({ "Identity": "0", "XErr": code, "Message": "", "Redirect": page });
            return ResponseTemplate::new(401).set_body_json(body);
        }
        Some(Trouble::AppNotApproved) => {
            let message = "Invalid app registration, see https://aka.ms/AppRegInfo";
            let body = json!({ "path": request.url.path(), "error": "FORBIDDEN", "errorMessage": message });
            return ResponseTemplate::new(403).set_body_json(body);
        }
        Some(Trouble::Status(status)) => return ResponseTemplate::new(*status),
        Some(Trouble::TooManyRequests { retry_after }) => {
            let answer = ResponseTemplate::new(429);
            return match retry_after {
                Some(seconds) => answer.insert_header("Retry-After", seconds.to_string()),
                None => answer,
            };
        }
        Some(Trouble::BareToken) => {
            let token = state.issue("bare");
            return ResponseTemplate::new(200).set_body_json(token);
        }
        Some(Trouble::Redirect(to)) => {
            return ResponseTemplate::new(307).insert_header("Location", to.as_str());
        }
        _ => {}
    }
    let good = match call {
        Call::Authorize => return authorize(state, request),
        Call::DeviceCode => device_code(state, request, trouble.as_ref()),
        Call::Token => token(state, request, trouble.as_ref()),
        Call::XboxUser => xbox_user(state, request),
        Call::Xsts => xsts(state, request, trouble.as_ref()),
        Call::Login => login(state, request, pair),
        Call::Entitlements => entitlements(state, request, pair, trouble.as_ref()),
        Call::Profile => profile(state, request),
    };
    let answer = match good {
        Ok(body) => ResponseTemplate::new(200).set_body_json(body),
        Err(refusal) => refusal,
    };
    match trouble {
        Some(Trouble::Stalled) => answer.set_delay(Duration::from_secs(3600)),
        _ => answer,
    }
}

/// The names and values of a form or a query.
struct Fields(Vec<(String, String)>);

impl Fields {
    fn of(request: &Request) -> Self {
        let mut url = request.url.clone();
        if request.method.as_str() == "POST" {
            url.set_query(std::str::from_utf8(&request.body).ok());
        }
        Self(url.query_pairs().into_owned().collect())
    }

    fn get(&self, name: &str) -> &str {
        let field = self.0.iter().find(|(key, _)| key == name);
        field.map_or("", |(_, value)| value)
    }

    fn secrets(&self) -> Vec<String> {
        let names = ["code", "code_verifier", "device_code", "refresh_token"];
        let values = names.map(|name| self.get(name).to_owned());
        values.into_iter().filter(|it| !it.is_empty()).collect()
    }
}

fn oauth_error(error: &str, description: &str) -> ResponseTemplate {
    let body = json!({ "error": error, "error_description": description, "error_codes": [700016] });
    ResponseTemplate::new(400).set_body_json(body)
}

/// Microsoft's page, for a player who says yes at once.
fn authorize(state: &mut State, request: &Request) -> ResponseTemplate {
    let query = Fields::of(request);
    let wanted = [
        ("client_id", CLIENT_ID),
        ("response_type", "code"),
        ("response_mode", "query"),
        ("scope", SCOPE),
        ("code_challenge_method", "S256"),
        ("prompt", "select_account"),
    ];
    if let Some((name, _)) = wanted
        .iter()
        .find(|(name, value)| query.get(name) != *value)
    {
        return oauth_error("invalid_request", &format!("{name} is wrong"));
    }
    let redirect_uri = query.get("redirect_uri").to_owned();
    let Ok(mut back) = Url::parse(&redirect_uri) else {
        return oauth_error("invalid_request", "redirect_uri is wrong");
    };
    let code = state.issue("code");
    back.query_pairs_mut()
        .extend_pairs([("code", code.as_str()), ("state", query.get("state"))]);
    let challenge = query.get("code_challenge").to_owned();
    state.browsers.push([code, challenge, redirect_uri]);
    ResponseTemplate::new(302).insert_header("Location", back.as_str())
}

type Answer = Result<Value, ResponseTemplate>;

fn device_code(state: &mut State, request: &Request, trouble: Option<&Trouble>) -> Answer {
    let form = Fields::of(request);
    if form.get("client_id") != CLIENT_ID || form.get("scope") != SCOPE {
        return Err(oauth_error(
            "invalid_request",
            "client_id or scope is wrong",
        ));
    }
    let (expires_in, interval) = match trouble {
        Some(Trouble::CodeTimes {
            expires_in,
            interval,
        }) => (*expires_in, *interval),
        _ => (900, 5),
    };
    let page = "https://www.microsoft.com/link";
    Ok(json!({
        "device_code": state.issue("device"),
        "user_code": USER_CODE,
        "verification_uri": page,
        "expires_in": expires_in,
        "interval": interval,
        "message": format!("To sign in, open {page} and enter the code {USER_CODE}."),
    }))
}

fn token(state: &mut State, request: &Request, trouble: Option<&Trouble>) -> Answer {
    let form = Fields::of(request);
    if form.get("client_id") != CLIENT_ID {
        return Err(oauth_error("invalid_client", "client_id is wrong"));
    }
    let good = match form.get("grant_type") {
        "authorization_code" => {
            let verifier = form.get("code_verifier");
            state.issued.push(verifier.to_owned());
            let sent = [
                form.get("code").to_owned(),
                URL_SAFE_NO_PAD.encode(Sha256::digest(verifier)),
                form.get("redirect_uri").to_owned(),
            ];
            let known = state.browsers.iter().position(|browser| *browser == sent);
            // A code works once.
            known.map(|at| state.browsers.remove(at)).is_some() && verifier.len() >= 43
        }
        "urn:ietf:params:oauth:grant-type:device_code" => {
            state.knows("device", form.get("device_code"))
        }
        "refresh_token" => state.knows("refresh", form.get("refresh_token")),
        _ => return Err(oauth_error("unsupported_grant_type", "")),
    };
    if !good {
        return Err(oauth_error("invalid_grant", "AADSTS70000: not one of mine"));
    }
    let mut body = json!({
        "token_type": "Bearer",
        "scope": "XboxLive.signin",
        "expires_in": 3600,
        "ext_expires_in": 3600,
        "access_token": state.issue("microsoft"),
    });
    if !matches!(trouble, Some(Trouble::NoRefreshToken)) {
        body["refresh_token"] = state.issue("refresh").into();
    }
    Ok(body)
}

/// Both Xbox services want the same two things of a request.
fn is_xbox_request(request: &Request, body: &Value, relying_party: &str) -> bool {
    let header = |name| request.headers.get(name).and_then(|it| it.to_str().ok());
    header("x-xbl-contract-version") == Some("1")
        && header("content-type") == Some("application/json")
        && body["RelyingParty"] == relying_party
        && body["TokenType"] == "JWT"
}

fn xbox_token(token: String, user_hash: &str) -> Value {
    json!({
        "IssueInstant": "2026-12-22T10:00:00.0000000Z",
        "NotAfter": "2027-01-05T10:00:00.0000000Z",
        "Token": token,
        "DisplayClaims": { "xui": [{ "uhs": user_hash }] },
    })
}

fn xbox_user(state: &mut State, request: &Request) -> Answer {
    let body: Value = request.body_json().unwrap_or_default();
    let properties = &body["Properties"];
    let ticket = properties["RpsTicket"].as_str().unwrap_or_default();
    let known = ticket.strip_prefix("d=");
    if is_xbox_request(request, &body, "http://auth.xboxlive.com")
        && properties["AuthMethod"] == "RPS"
        && properties["SiteName"] == "user.auth.xboxlive.com"
        && known.is_some_and(|token| state.knows("microsoft", token))
    {
        Ok(xbox_token(state.issue("xbox"), USER_HASH))
    } else {
        Err(ResponseTemplate::new(400))
    }
}

fn xsts(state: &mut State, request: &Request, trouble: Option<&Trouble>) -> Answer {
    let body: Value = request.body_json().unwrap_or_default();
    let properties = &body["Properties"];
    let user = properties["UserTokens"][0].as_str().unwrap_or_default();
    if !is_xbox_request(request, &body, "rp://api.minecraftservices.com/")
        || properties["SandboxId"] != "RETAIL"
        || !state.knows("xbox", user)
    {
        return Err(ResponseTemplate::new(400));
    }
    let user_hash = match trouble {
        Some(Trouble::OtherUserHash) => OTHER_USER_HASH,
        _ => USER_HASH,
    };
    Ok(xbox_token(state.issue("xsts"), user_hash))
}

fn login(state: &mut State, request: &Request, pair: &str) -> Answer {
    let body: Value = request.body_json().unwrap_or_default();
    let identity = match pair {
        "launcher" if body["platform"] == "PC_LAUNCHER" => &body["xtoken"],
        "launcher" => &Value::Null,
        _ => &body["identityToken"],
    };
    let prefix = format!("XBL3.0 x={USER_HASH};");
    let xsts = identity.as_str().and_then(|it| it.strip_prefix(&prefix));
    if !xsts.is_some_and(|token| state.knows("xsts", token)) {
        return Err(ResponseTemplate::new(401));
    }
    Ok(json!({
        "username": "0f4e0000-0000-4000-8000-not0the0uuid",
        "roles": [],
        "access_token": state.issue(&format!("minecraft-{pair}")),
        "token_type": "Bearer",
        "expires_in": 86400,
    }))
}

fn has_bearer(state: &State, request: &Request, kind: &str) -> bool {
    let header = request.headers.get("authorization");
    let bearer = header.and_then(|it| it.to_str().ok()?.strip_prefix("Bearer "));
    bearer.is_some_and(|token| state.knows(kind, token))
}

fn entitlements(state: &State, request: &Request, pair: &str, trouble: Option<&Trouble>) -> Answer {
    let has_id = Fields::of(request).get("requestId").len() == 36;
    let kind = format!("minecraft-{pair}");
    if !has_bearer(state, request, &kind) || (pair == "launcher" && !has_id) {
        return Err(ResponseTemplate::new(401));
    }
    let names: &[&str] = match trouble {
        Some(Trouble::Owns(names)) => names,
        _ => &["product_minecraft", "game_minecraft"],
    };
    let item = |name: &&str| json!({ "name": name, "signature": "fake" });
    let items: Vec<Value> = names.iter().map(item).collect();
    Ok(json!({ "items": items, "signature": "fake", "keyId": "1" }))
}

fn profile(state: &State, request: &Request) -> Answer {
    if !has_bearer(state, request, "minecraft") {
        return Err(ResponseTemplate::new(401));
    }
    Ok(json!({ "id": PLAYER_ID, "name": PLAYER_NAME, "skins": [], "capes": [] }))
}
