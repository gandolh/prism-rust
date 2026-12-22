# Task 13: The sign-in chain against a local fake

**Depends on:** brief 02, in `done/`.

**Builder:** Opus: OAuth with PKCE, a loopback listener, six services, their refusals and token hygiene; a mistake here leaks a token or locks a player out.

**Before you start:** run `brief-board guide`.

## Context

Online play needs a Microsoft account that owns the game. The chain is six calls, Microsoft, Xbox
Live, XSTS, the Minecraft login, entitlements and the profile, laid out exactly in
[sign-in.md](../../wiki/sign-in.md). The owner has yet to register the Azure app and send Mojang's
form; no client ID is available to builders ([overview.md](../../wiki/overview.md)). So this brief builds
the whole chain in core and proves every step and every refusal against a local fake. Brief 14 adds
accounts and the keyring on top of it, brief 35 the Accounts screen; brief 15 makes the first real
sign-in once Mojang approves. There is no UI here.

Brief 02 left the HTTP client, `BuildInfo` with `msa_client_id` (read by `option_env!`), and
`Endpoints` with the Microsoft login, Xbox user, XSTS and Minecraft services hosts, plus
`Endpoints::mock(base)`, which maps every host to `<base>/<host>/` and refuses any other. In Prism, read
`launcher/minecraft/auth/AuthFlow.cpp` (the steps in order, each with its own failure) and
`launcher/minecraft/auth/steps/` (`MSAStep.cpp`, `MSADeviceCodeStep.cpp`, `XboxUserStep.cpp`,
`XboxAuthorizationStep.cpp`, `LauncherLoginStep.cpp`, `EntitlementsStep.cpp`,
`MinecraftProfileStep.cpp`), plus `launcher/minecraft/auth/Parsers.cpp` for the reply shapes. Never
take Prism's client ID.

## Decisions

- Modules as [architecture.md](../../wiki/architecture.md) names them: `msa.rs` (step 1, PKCE,
  device code, refresh), `xbox.rs` (steps 2 and 3), `minecraft.rs` (steps 4 to 6), `chain.rs` (the
  order), plus `loopback.rs` for the redirect listener.
- The client ID is a value: `ChainConfig { client_id, scope, login_api, endpoints }`. Tests pass a
  made-up ID; only the binaries read `BuildInfo`'s `msa_client_id`.
  Absent, sign-in returns `NotAvailable` ("sign-in isn't available in this build"). The ID is never
  logged or printed.
- Scope `XboxLive.signin offline_access`, tenant `consumers` (sign-in.md). Prism's scope string is
  brief 15's fallback if no refresh token comes back.
- Main flow, `msa::browser_sign_in(config, open_url, cancel)`: PKCE S256 with a 32-byte verifier,
  a random `state`, `prompt=select_account`, redirect `http://localhost:<port>`. The listener binds
  `127.0.0.1` on a free port and `::1` on the same port when it can, reads one request line, checks
  `state`, answers "You can close this tab and go back to Prism Rust.", and gives up after 10 minutes.
  `open_url` is a callback: core never opens a browser itself.
- Fallback, `msa::device_code_sign_in(config, show_code, cancel)`: RFC 8628 polling at `interval`,
  5 s more on `slow_down`; the dev CLI's only flow.
- Steps 2 to 6 per sign-in.md: `RpsTicket` with `d=`, the XSTS `uhs` checked against step 2's, then
  the login pair. `LoginApi::Launcher` (Prism's `/launcher/login` and `/entitlements/license`) is the
  default; `LoginApi::Xbox` (`/authentication/login_with_xbox`, `/entitlements/mcstore`) sits behind the switch. Both
  gate on `product_minecraft`. Not owned stops before the profile call.
- A sign-in returns `SignedIn { profile { uuid, name }, minecraft_token, expires_at, refresh_token,
  client_id }`.
- `chain::refresh(config, refresh_token)` runs the token grant and steps 2 to 6 again (no Xbox token
  cached) and returns `Refreshed { refresh_token: Option<Secret>, result: Result<SignedIn, auth::Error> }`.
  The token is there once the grant has answered with one, even when a later step fails: Microsoft
  hands out a new one on every use, and the older one expires sooner. The caller saves it at once,
  whatever the result (brief 14).
- Tokens live in a `Secret` newtype whose `Debug` and `Display` print `<redacted>`; reading one takes
  an explicit `expose()`. No tracing field ever holds one. `SignedIn`'s `Debug` prints its client ID as
  `<redacted>` too.
- 429: honour `Retry-After`, otherwise wait from 10 s, doubling; give up after 3 retries or a minute
  in all (Prism's numbers).
- Errors, `auth::Error` with a `kind()`: `NotAvailable`, `AppNotRegistered` (step 1's `invalid_client`
  or `unauthorized_client`), `Cancelled` (`access_denied` or the cancel token), `Declined`,
  `CodeExpired`, `Xbox { refusal, code }` (the refusal has one variant per XErr in sign-in.md, and
  `Other`; the code is always kept, and the error's text ends "(Xbox error 2148916238)", because adults
  have been told they have a child account and only the code settles it),
  `AppNotApproved` (step 4's 403 "Invalid app registration"), `NotOwned`, `NoProfileName` (404),
  `RateLimited`, `SignInAgain` (`invalid_grant`), `ServiceDown` (5xx, timeouts), `Offline`, and
  `Protocol` for a bad `state`, a `uhs` mismatch, device code's `bad_verification_code` (Microsoft
  doesn't know the device code we sent) or an unreadable reply. It is the auth module's own
  enum, converted into brief 01's `Error` with an existing `ErrorKind` (`Offline`, `ServerDown`,
  `Cancelled`, `Unsupported`, `Other`) where a caller needs one; no new `ErrorKind`, so
  `ErrorKind::sentence()` doesn't change. Player sentences are brief 35's.
- New crates: `getrandom` 0.4.4 and `base64` 0.23.1 (both MIT OR Apache-2.0) for the verifier and
  `state`, and reqwest's `form` feature for the form posts.
- The dev CLI: `sign-in [--login-api launcher|xbox]` runs device code, prints Microsoft's instruction,
  then "Signed in as <name>. Owns Minecraft: yes. Refresh token: <n> characters." and never a token.
  Debug builds also take `--services <url>` (`Endpoints::mock(url)`, for the fake) and
  `--client-id <id>`; release builds don't know them.

## Files you OWN

- `crates/core/src/auth/` (`mod.rs`, `msa.rs`, `loopback.rs`, `xbox.rs`, `minecraft.rs`, `chain.rs`)
- `crates/core/src/auth/fake.rs` behind the core feature `fake-services`, and
  `crates/core/tests/auth_chain.rs`
- `crates/cli/src/`: the `sign-in` command; `crates/cli/tests/sign_in.rs`
- Root `Cargo.toml`, `crates/core/Cargo.toml`, `crates/cli/Cargo.toml`, `Cargo.lock`: `getrandom`,
  `base64`, the reqwest feature, the `fake-services` feature; `deny.toml`: allowlist entries the new
  crates need, each named in the outcome note
- `corpus/wiki/sign-in.md` (Microsoft's real reply to an unknown client ID),
  `corpus/wiki/architecture.md` (`loopback.rs`, `fake.rs`), `corpus/wiki/engineering.md` (two crates),
  `corpus/wiki/status.md`, `corpus/log.md`

## Files you must NOT touch

`crates/app/`, other core modules (`crates/core/src/launch/` included: brief 14 wires accounts into
launches), `xtask/`, `LICENSE`, `README.md`.

## What to do

1. The fake, `auth::fake::FakeServices` in `crates/core/src/auth/fake.rs`, compiled only with the
   core feature `fake-services` (wiremock becomes an optional dependency of core): one server that
   answers all six steps under `<base>/<host>/<path>`, as `Endpoints::mock` maps them, with switches
   for every failure below. Core reaches it in its own tests through a dev-dependency on itself with
   the feature (`prism-rust-core = { path = ".", features = ["fake-services"] }`), the CLI through a
   dev-dependency with the feature; so `cargo xtask check` runs them with no flag (check that it
   does), and the app never enables it. Brief 14 shares it. Its token endpoint checks the
   `code_verifier` against the `code_challenge` it saw (a custom `Respond`), and its Xbox matcher
   checks the `d=` prefix.
2. `msa.rs`, `loopback.rs`, `xbox.rs`, `minecraft.rs`, `chain.rs`, `Secret`, the error kinds.
3. Tests, all against the fake, with Tokio's paused clock for waits:
   - PKCE: RFC 7636's vector (verifier `dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk` gives
     challenge `E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM`).
   - Browser flow end to end: `open_url` hands the URL to the test, which reads `redirect_uri` and
     `state` and sends the browser's `GET /?code=...&state=...` to the listener; a wrong `state` and
     `error=access_denied` each fail; a request for `/favicon.ico` is ignored.
   - Device code: pending, `slow_down`, success; `authorization_declined`; `expired_token`;
     `bad_verification_code` is `Protocol`.
   - Every XErr in sign-in.md's table, and an unknown one; the 403 with "Invalid app registration";
     not owned (empty `items`, and items without `product_minecraft`); 404 profile; a `uhs`
     mismatch; 429 with `Retry-After` then success; 429 four times; 500; `invalid_grant` on refresh
     (no token back); refresh rotating the token; a refresh whose Xbox step answers 500 still giving
     back the new refresh token. Every Xbox error's text holds its code.
   - Both login pairs.
   - `format!("{:?}")` of `SignedIn` and of every error holds none of the fake's token strings and not
     the made-up client ID.
4. The CLI command and its test: run the built binary with `--services` and `--client-id` against the
   fake; stdout holds the profile name and the length line and none of the fake's tokens. Without a
   client ID it prints "Sign-in isn't available in this build." and exits non-zero.
5. Live check: a debug build runs `sign-in --client-id <a random GUID>` against the real Microsoft
   endpoint. Expect `AppNotRegistered`; record Microsoft's error code and description in sign-in.md.

## Acceptance

- [ ] `cargo xtask check` passes, and the tests above.
- [ ] The live check's output is quoted in the outcome note and recorded in sign-in.md.
- [ ] `bash corpus/lint.sh` passes.

## Outcome (2026-12-22)

Built. `cargo xtask check` passes with 200 tests, 28 of them new. No real account has signed in: that is brief 15.

**The live check,** once, with a debug build, a GUID made for it and the User-Agent `PrismRust/0.1.0`. The Microsoft error code is
`unauthorized_client` with AADSTS700016, so the kind is `AppNotRegistered`. Exit code 1, nothing on stdout, and on stderr (the trace
and correlation IDs are cut here; the GUID was already `<redacted>`):

```text
Sign-in isn't available in this build.
Details: Sign-in isn't available in this build.: Microsoft refused: unauthorized_client. AADSTS700016: Application with identifier '<redacted>' was not found in the directory '9188040d-6c67-4c5b-b112-36a304b66dad'. This can happen if the application has not been installed by the administrator of the tenant or consented to by any user in the tenant. You may have sent your authentication request to the wrong tenant. Trace ID: ... Correlation ID: ... Timestamp: 2026-12-22 21:28:47Z
Log folder: ...
```

That run logged at `trace`. The GUID was in neither the log nor the output.

**The public API of core (`auth`):**

```rust
msa::browser_sign_in(&ChainConfig, open_url: impl FnOnce(&str), &CancellationToken) -> Result<MicrosoftTokens, Error>
msa::device_code_sign_in(&ChainConfig, show_code: impl FnOnce(&DeviceCode), &CancellationToken) -> Result<MicrosoftTokens, Error>
chain::finish(&ChainConfig, MicrosoftTokens, on_step: impl Fn(Step), &CancellationToken) -> Result<SignedIn, Error>
chain::refresh(&ChainConfig, &Secret) -> Refreshed                      // all four are async
struct Refreshed { refresh_token: Option<Secret>, result: Result<SignedIn, Error> }
struct SignedIn { profile: Profile { uuid: Uuid, name: String }, minecraft_token: Secret, expires_at: SystemTime, refresh_token: Secret, client_id: Secret }
struct ChainConfig { client_id: Option<Secret>, scope: String, login_api: LoginApi, endpoints: Endpoints }   // ChainConfig::new(Option<&str>, Endpoints)
struct DeviceCode { user_code: String, verification_uri: String, message: String, expires_in: Duration }
enum Step { Xbox, Ownership, PlayerName }
Error::kind() -> Kind          // Kind::Xbox { refusal: XboxRefusal, code: u64 }; `error::Error: From<auth::Error>`
Secret::new(..), Secret::expose(&self) -> &str                          // not Serialize
```

A new sign-in is one of the two `msa` calls and then `chain::finish`.

**Where a token could have got out,** and what holds it in, each with a test: the log at `trace`, of the HTTP libraries too; an
error's `Debug`, text and causes; the JSON parser's own error, which quotes the value it stopped at; Microsoft's error text, which
repeats what was sent; a redirect that would repeat a request's body to another server; the dev CLI's stdout, stderr and log file.

**Choices the brief left open,** or that differ from it:

- `auth/` has two files more, `error.rs` and `http.rs`.
- The sign-in has its own `reqwest` client, not `net::client::Client`. That one follows redirects, and a 307 would hand the token to
  the server it names. An option on `ClientOptions` could join the two again.
- `Kind::NoListener` is new: brief 35 switches to the code when nothing can listen, so it has to tell that case apart.
- `chain::finish` reports its steps, because brief 35 shows them and may not change core.
- Ten minutes without the browser are `CodeExpired`, the one kind that says "start again" without blaming Microsoft.
- A poll that gets no answer doubles the interval and goes on, as RFC 8628 and Prism have it. Everywhere else a 5xx or a timeout is
  `ServiceDown` at once.
- `interaction_required` and `consent_required` are `SignInAgain`, `temporarily_unavailable` and `server_error` are `ServiceDown`
  (Microsoft's own tables).
- A wrong clock becomes core's `ClockWrong`, which has better words than `Offline`.
- A `Retry-After` that is a date counts as none, since this computer's clock may be wrong.

**For brief 14:** `Refreshed` is `must_use`. Save `refresh_token` when it is there, before looking at `result`. Dropping the `refresh`
future can lose a new token; the old one still works. The fake has `refresh_token()` for a saved sign-in, `plan(call, trouble)` for
each refusal, `secrets()` for what no output may hold and `asked()` for the calls so far.

**For brief 15:** the scope and the login pair are `SCOPE` and `LoginApi`'s default in `auth/mod.rs`. A sign-in without a refresh token
fails as `Protocol` and says that the scope may be wrong.

`deny.toml` needed no new entry. The tests ran on Linux only; the listener on Windows is still to be checked with
`cargo xtask win test`.
