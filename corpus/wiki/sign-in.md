---
summary: How a third-party launcher signs a player in with a Microsoft account and gets a Minecraft token, exact enough to build and to fake - the Microsoft OAuth flows (authorization code with PKCE on a loopback redirect first, device code as the fallback), the Xbox Live and XSTS calls, the Minecraft login, entitlements and profile, what fills the launch arguments, lifetimes, refresh, keyring storage, several accounts and the errors to map. Also the owner's Azure registration and Mojang's review form, where Prism does each step, and the offline-profile rule. Also what core's redirect listener does with each visitor, and Microsoft's real answer to an unknown client ID. Checked on 2026-12-21 against Microsoft's identity docs, the Minecraft Wiki, Mojang's review form and Prism's source; brief 13 built the chain against a fake, and one live call, to step 1, was made on 2026-12-22.
updated: 2026-12-28
---
# Signing in with a Microsoft account

Checked on 2026-12-21 against Microsoft's identity platform docs, the Minecraft Wiki's Microsoft authentication page, the live text of Mojang's review form and Prism Launcher's source (commit of 2026-12-20). Prism Rust has no approved client ID yet. Step 1 comes from Microsoft's docs, steps 2 to 6 from the wiki and Prism's source, marked where the two differ. Core's `auth/` builds all of it, proven against a fake (brief 13). The only live call so far asked for a device code with a made-up client ID. Launch arguments: [launching.md](launching.md). The offline rule: [decisions.md](decisions.md).

## The chain

| Step | Call | Gives |
| --- | --- | --- |
| 1 | Microsoft OAuth, `consumers` tenant | Microsoft access token, refresh token |
| 2 | Xbox Live user authenticate | Xbox user token, user hash `uhs` |
| 3 | XSTS authorize for the Minecraft relying party | XSTS token |
| 4 | Minecraft login | Minecraft access token, 24 hours |
| 5 | Entitlements | whether the account owns the game |
| 6 | Minecraft profile | player UUID and name, or 404 |

Every call is HTTPS with JSON except step 1, which is OAuth form posts. Make the base URLs configurable in debug builds so a local fake can answer all six (brief 13).

## Step 1: Microsoft OAuth

Endpoints live under `https://login.microsoftonline.com/consumers/oauth2/v2.0/`. The tenant must be `consumers`: the wiki says `XboxLive.signin` works only there. Scope: `XboxLive.signin offline_access`. The wiki requires `XboxLive.signin`; Microsoft returns a refresh token only for `offline_access`. Prism sends `XboxLive.SignIn XboxLive.offline_access` instead, which is proven in a shipped launcher; if the first real sign-in (brief 15) gets no `refresh_token`, switch to Prism's string. A public client sends no secret.

**Recommended: authorization code with PKCE on a loopback redirect.**

1. Make a random `code_verifier` (43 to 128 characters) and `code_challenge` = base64url(SHA-256(verifier)), no padding. Make a random `state`.
2. Listen on a free port on `127.0.0.1`, and on `::1` with the same port when IPv6 is there.
3. Open the system browser at `authorize` with `client_id`, `response_type=code`, `redirect_uri=http://localhost:<port>`, `response_mode=query`, `scope`, `state`, `code_challenge`, `code_challenge_method=S256`, `prompt=select_account`.
4. The browser comes back with `GET /?code=...&state=...`, or `error=access_denied` when the player cancels. Check `state`, answer with a short "you can close this tab" page, close the listener.
5. POST form to `token`: `client_id`, `grant_type=authorization_code`, `code`, `redirect_uri` (the same string as in step 3, port included), `code_verifier`, `scope`. The reply carries `access_token`, `token_type`, `expires_in`, `scope` and `refresh_token`.

**Fallback: device code.** POST form to `devicecode` with `client_id` and `scope`. The reply: `device_code`, `user_code`, `verification_uri`, `expires_in` (15 minutes by default), `interval`, `message`; Microsoft sends no `verification_uri_complete`, so the player types the code. Poll `token` every `interval` seconds with `grant_type=urn:ietf:params:oauth:grant-type:device_code`, `client_id`, `device_code`. Keep polling on `authorization_pending`; add 5 seconds on `slow_down` (RFC 8628, as Prism does); stop on `authorization_declined`, `bad_verification_code` or `expired_token`. The app registration needs "Allow public client flows" set to Yes; no redirect URI is involved.

Why this order: the loopback flow is one click in the browser the player already uses, with their saved Microsoft session, and it is what RFC 8252 advises for native apps. Device code covers the cases the loopback can't: a firewall that blocks the listener, a browser on another machine, a remote session. Offer it as "Use a code instead" in the same dialog rather than running both at once.

**A poll that gets no answer** (a timeout, a 5xx, no network) doesn't end the sign-in. RFC 8628, section 3.5, has the client poll less often after a timeout and advises doubling the interval, which Prism does. Core does the same until the code expires.

**The errors.** Beyond the ones above, Microsoft's table for the token endpoint has `interaction_required` and `consent_required` (the player must sign in again) and `temporarily_unavailable` (read 2026-12-22). `invalid_grant` also covers an authorization code or a verifier that is wrong or too old.

**An unknown client ID** gets the error `unauthorized_client` from `devicecode`, with this description (2026-12-22, a random GUID):

```text
AADSTS700016: Application with identifier '<client ID>' was not found in the directory '9188040d-6c67-4c5b-b112-36a304b66dad'. This can happen if the application has not been installed by the administrator of the tenant or consented to by any user in the tenant. You may have sent your authentication request to the wrong tenant.
```

A trace ID, a correlation ID and the time follow. The directory is the one all personal accounts share. The description repeats the client ID, so core takes out whatever it sent before the text goes into an error.

Prism runs both at once in one dialog (`MSALoginDialog.cpp`): a browser link and a device code with a QR code, and the first to finish wins. Its browser flow uses Qt's `QOAuth2AuthorizationCodeFlow` with a custom URL scheme `<binary>://oauth/microsoft`, or a loopback server when the build is portable, an AppImage or has no scheme handler registered (`MSAStep.cpp`). That Qt adds PKCE was not checked in Qt's source.

Redirect URI rules (Microsoft's docs): `http` is allowed only for `localhost`; the port of a `localhost` redirect is ignored, so registering `http://localhost` matches any port; Microsoft prefers `127.0.0.1` (firewalls, renamed interfaces), but the portal won't take `http://127.0.0.1` without editing `replyUrlsWithType` in the app manifest; `[::1]` isn't supported; apps that sign in personal accounts can't use query parameters in redirect URIs; a redirect with no path comes back with a trailing slash (`http://localhost:7071/`), so the listener sees path `/`.

## The redirect listener, as built

`auth/loopback.rs` listens on a port the system picks, on `127.0.0.1` and, when it can, on `::1`. The port is free again after every ending.

| What comes in | What happens |
| --- | --- |
| `GET /` with this sign-in's `state`, once | the page "You can close this tab and go back to Prism Rust."; the code, or Microsoft's `error`, goes on |
| `GET /` with a wrong, missing or doubled `state` | the same page, and the sign-in fails as `Protocol`, whatever else the address says |
| another path (`/favicon.ico`), another method, no HTTP at all | 404, and it goes on waiting |
| a request line over 8 KiB | 414, and it goes on waiting |
| a connection that sends nothing | it waits in a task of its own, so the real request gets through |
| headers that never end | the answer goes out after 5 seconds |
| a second sign-in at the same time | it has its own port, `state` and verifier; an answer that reaches the wrong one fails that one alone |
| the cancel token, or 10 minutes with no answer | `Cancelled`, or `CodeExpired` |

## Step 2: Xbox Live user token

POST `https://user.auth.xboxlive.com/user/authenticate`, headers `Content-Type: application/json`, `Accept: application/json`, `x-xbl-contract-version: 1`:

```json
{"Properties": {"AuthMethod": "RPS", "SiteName": "user.auth.xboxlive.com", "RpsTicket": "d=<Microsoft access token>"},
 "RelyingParty": "http://auth.xboxlive.com", "TokenType": "JWT"}
```

Reply: `IssueInstant`, `NotAfter`, `Token`, `DisplayClaims.xui[0].uhs`. The `d=` prefix is required for tokens from an Azure app.

## Step 3: XSTS token

POST `https://xsts.auth.xboxlive.com/xsts/authorize`, same headers:

```json
{"Properties": {"SandboxId": "RETAIL", "UserTokens": ["<Xbox user token>"]},
 "RelyingParty": "rp://api.minecraftservices.com/", "TokenType": "JWT"}
```

Reply: the same shape as step 2. Prism checks that `uhs` matches step 2's. A refusal is HTTP 401 with a JSON body holding `XErr`:

| XErr | Meaning | Tell the player |
| --- | --- | --- |
| 2148916227 | account banned from Xbox | can't sign in |
| 2148916229 | a parent's settings block online play (Prism) | ask a parent |
| 2148916233 | no Xbox profile yet | sign in once on Xbox's website to create one |
| 2148916234 | Xbox terms not accepted (Prism) | accept them on Xbox's website |
| 2148916235 | Xbox Live not offered in the account's country | can't sign in |
| 2148916236, 2148916237 | adult verification in South Korea (wiki); Prism reads them as proof of age and a playtime limit | follow the page Microsoft shows |
| 2148916238 | child account not in a Microsoft family; the wiki says only custom Azure apps see it, which includes ours | an adult adds the child to a family |
| 2148916262 | invalid request, such as an expired Xbox token (wiki) | rerun the chain once, then report a bug |

## Step 4: Minecraft login

Steps 4 and 5 come in two pairs. Prism swapped the wiki's pair for its own in one commit, its Game Pass change of 2021-11-10 (`475d949a1`), which also added the name picker.

- The wiki's login: POST `https://api.minecraftservices.com/authentication/login_with_xbox`, body `{"identityToken": "XBL3.0 x=<uhs>;<XSTS token>"}`. Reply: `username`, `roles`, `access_token` (a JWT), `token_type` `Bearer`, `expires_in` 86400.
- Prism's login: POST `https://api.minecraftservices.com/launcher/login`, body `{"xtoken": "XBL3.0 x=<uhs>;<XSTS token>", "platform": "PC_LAUNCHER"}`. Prism reads `access_token`, `expires_in` and `username` from the reply.

`username` is an internal id, not the player's name or UUID. Use one pair, never a mix (untested). Start with Prism's pair: a shipped, approved launcher uses it and adopted it for Game Pass. Keep the wiki's pair behind a switch, have the local fake answer both, and let the first real sign-in (brief 15) settle which stays. Until Mojang approves the client ID the login fails with 403 and `Invalid app registration, see https://aka.ms/AppRegInfo` (community-reported: Microsoft Q&A, CmlLib's docs).

## Step 5: entitlements

- The wiki's pair: GET `https://api.minecraftservices.com/entitlements/mcstore` with `Authorization: Bearer <Minecraft token>`. Reply: `items[]` of `{name, signature}` plus a signed JWT; `items` is empty when the account doesn't own the game. Names include `product_minecraft` and `game_minecraft`.
- Prism's pair: GET `https://api.minecraftservices.com/entitlements/license?requestId=<random UUID>`, Bearer. It sets "owns" when `product_minecraft` is present and "can play" for `game_minecraft`, and gates both launches and the offline rule on "owns".

With either pair, gate on `product_minecraft`, Prism's rule. That Prism's endpoint lists Game Pass players is inferred from the commit, not checked; whether `mcstore` does is unknown.

## Step 6: profile

GET `https://api.minecraftservices.com/minecraft/profile`, Bearer. Reply: `id` (32 hex digits, no dashes), `name`, `skins[]`, `capes[]`. A 404 with `"error": "NOT_FOUND"` means the account has never picked a player name (common for Game Pass players). Prism offers a name picker (`ProfileSetupDialog.cpp`, POST `/minecraft/profile` with `profileName`); Prism Rust can send the player to the official launcher instead.

## What the launch gets

`auth_player_name` = profile name, `auth_uuid` = profile id, `auth_access_token` = Minecraft token, `auth_session` = `token:<token>:<uuid>`, `user_type` = `msa`, `user_properties` = `{}`. Drop `--xuid` and `--clientId` with their values, as Prism does: `${clientid}` is the game's telemetry id (a base64 UUID per the wiki), not the Azure client ID, and where the official launcher gets the xuid wasn't confirmed (Prism once took it from a second XSTS call for `http://xboxlive.com` and removed that call on 2026-02-03). Mask the token, session and UUID in every log line and the log viewer; Prism replaces them with `<ACCESS TOKEN>`, `<SESSION ID>` and `<PROFILE ID>` (`MinecraftInstance.cpp`, `LaunchTask.cpp`).

## Lifetimes and refresh

- Microsoft access token: short-lived; read `expires_in`. It is used only for step 2.
- Refresh token: each refresh returns a new one; save it at once and drop the old. Microsoft's auth-code page says refresh tokens have no specified lifetime; its refresh-token page lists 90 days for public clients but doesn't name personal accounts. Treat `invalid_grant` as "sign in again".
- Xbox and XSTS tokens: Prism's sample shows a 14-day `NotAfter`; don't cache them, rerun steps 2 to 6 on every refresh.
- Minecraft token: 24 hours. Prism refreshes when under 12 hours remain, before a launch, and never for an account whose game is running.

Refresh is POST form to `token` with `client_id`, `grant_type=refresh_token`, `refresh_token`, `scope`, then steps 2 to 6. `chain::refresh` returns Microsoft's new token beside the result, so it can be saved even when Xbox fails afterwards. Store the client ID that issued a refresh token: a token from a dev build's ID won't refresh under the release ID; Prism marks such an account disabled and asks for a new sign-in. When the network is down, Prism launches with the saved name and UUID in offline mode: singleplayer works, online servers refuse it.

## Storage and several accounts

- The refresh token goes in the OS keyring, one entry per account, keyed by a random internal account id, never by email or gamertag. Never a file (repo rule).
- Windows caps a credential's secret at 2,560 bytes (`CRED_MAX_CREDENTIAL_BLOB_SIZE`); a store that writes UTF-16 halves that to 1,280 characters. Microsoft doesn't document the refresh token's length: measure the first real one (brief 15) and split across numbered entries if needed.
- Linux may have no Secret Service running (no GNOME Keyring or KWallet). Say so and keep the account in memory for that session only; never fall back to a file in silence.
- The Minecraft token can stay in memory; one refresh per launcher start is a few HTTPS calls.
- Non-secret data goes in an accounts file in the data folder: internal id, profile UUID and name, the client ID used, the ownership result and when it was checked (the offline rule needs it without a network), which account is the default.
- Adding an account whose profile UUID is already there replaces it (Prism's `AccountList::addAccount`). Signing out deletes the keyring entry and the file record.

**As built** (`auth/accounts/`, `auth/secret_store.rs`, 2026-12-28). A refresh token is written in parts of 1,000 characters, `<id>`, `<id>.1`, `<id>.2`, under the service `PrismRust`, on every system. The first part starts with the number of parts and a line end, and that number wins over the one in `accounts.toml`, which is older when the file couldn't be written. When the list loads, a `probe` entry is written, read and deleted: if that fails, sign-ins live in memory until the launcher closes, and the store is only asked to delete what an earlier start saved in it. An account whose entries it refuses to delete stays in the list; where there is no store at all, the account goes and the player hears that its sign-in is still there. `prism-rust-cli accounts keyring-check` does the same with 3,000 characters:

- Windows 11, 2026-12-28: "Keyring: works (3 parts)", and `cmdkey /list` has no `PrismRust` entry afterwards.
- WSL, which has a message bus and no Secret Service: `The name org.freedesktop.secrets was not provided by any .service files`, so the no-keyring sentence. No Linux desktop and no Mac was tried.
- A full Credential Manager is known only by the text "Windows error code 8": `windows-native-keyring-store` 1.1.0 keeps the error's type private. If a later version words it otherwise, the player reads the write-failed sentence. No full store was tried.

Prism keeps every token, the refresh token included, in a plaintext `accounts.json`; Prism Rust doesn't copy that.

## Other errors

| Signal | Meaning | What to do |
| --- | --- | --- |
| 403 from step 4 | client ID not approved by Mojang | developer problem; show "this build can't sign in yet" |
| empty `items` / no `product_minecraft` | account doesn't own the game | say so; Prism offers a demo launch instead |
| 404 from step 6 | no player name | send the player to pick one |
| 429 anywhere | rate limit | honour `Retry-After`; Prism backs off from 10 s and gives up after 3 retries or a minute |
| 5xx, timeout | service trouble | keep the account, retry later |

## The owner's steps

1. Register an app in Microsoft Entra (Azure portal, App registrations). Name: the review form refuses names containing Mojang, Minecraft, Microsoft, Live, Xbox, Discord or Hypixel. Account type: personal Microsoft accounts.
2. Authentication: add the platform "Mobile and desktop applications" with redirect URI `http://localhost`; set "Allow public client flows" to Yes. No secret, no certificate.
3. Note the Application (client) ID and the Directory (tenant) ID. The client ID appears in every sign-in URL, so it isn't secret in OAuth terms, but the repo rule keeps it out of git and logs: the build reads it from the environment.
4. Send Mojang's review form, `https://aka.ms/mce-reviewappid` ("AppID Review"): confirm the EULA and usage guidelines, a contact email checked against the Azure account, request type, app name, client ID, tenant ID, website, justification. The form says an app must verify ownership and require sign-in before gameplay or server access, and that apps bypassing authentication, ownership or license checks won't be approved whatever the server setup. "Submissions are reviewed weekly."
5. Wait. Steps 1 to 3 of the chain work before approval; step 4 returns 403 until then.

Confirmed from primary sources: Mojang allow-lists new apps by hand and existing apps kept access (Mojang's help article, archived 2025-02-08; the live page didn't render on 2026-12-21; the wiki dates the rule to apps created after May 2023); the form's text and name rule; Microsoft's redirect and public-client rules. Community-reported only: the 403 text, approval taking days to weeks, a Q&A answer claiming the Xbox developer program is needed (likely wrong).

Prism ships its own client ID (CMake `Launcher_MSA_CLIENT_ID`), lets a user override it in settings (`MSAClientIDOverride`, `Application.cpp`), and its README tells forks to use their own keys. A Prism Rust build must ship its own ID.

## Offline profiles

Before sign-in exists, an offline profile is a dev CLI flag only. After, Prism's rule: an offline profile can be added only while an account with `product_minecraft` is stored (`AccountListPage.cpp` calls `AccountList::anyAccountIsValid()`). Check it again at launch, from the saved ownership result, so removing the last owning account locks offline profiles too. With no owning account Prism launches the demo (`LaunchController.cpp`). The review form's refusal of apps that bypass ownership checks is why this gate stays. Name and UUID rules: [launching.md](launching.md).

## Traps

- `RpsTicket` without `d=` fails.
- `prompt=select_account` is what lets a second account be added; without it the browser reuses the signed-in one.
- `localhost` may resolve to `::1`: a listener on `127.0.0.1` alone can miss the redirect.
- `redirect_uri` must be the same string in both requests, port included.
- `username` from step 4 isn't the player's name or UUID.
- Redirects: a 307 or 308 repeats a request's body, token included, to the server it names. The sign-in's HTTP client follows none.
- `serde_json`'s errors quote the value they stumbled on, which can be a token. Keep the line and column, not the error.
- Refresh tokens rotate: two launcher processes refreshing one account lose the newer token. Microsoft doesn't revoke the older one ([refresh tokens](https://learn.microsoft.com/en-us/entra/identity-platform/refresh-tokens), read 2026-12-22), but it expires sooner. Allow one process, or lock per account.
- Dev and release builds with different client IDs can't share accounts.
- The game's command line holds the token: mask it in logs, crash reports and support copies.

## Sources

- Microsoft identity platform docs, read 2026-12-21: https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow, https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-device-code, https://learn.microsoft.com/en-us/entra/identity-platform/refresh-tokens, https://learn.microsoft.com/en-us/entra/identity-platform/reply-url; `CREDENTIALW`: https://learn.microsoft.com/en-us/windows/win32/api/wincred/ns-wincred-credentialw
- Minecraft Wiki: https://minecraft.wiki/w/Microsoft_authentication, https://minecraft.wiki/w/Java_Edition_client_command_line_arguments
- Mojang's review form https://aka.ms/mce-reviewappid (live text, 2026-12-21); https://aka.ms/AppRegInfo, the help article it opens (Wayback copy of 2025-02-08).
- RFC 8252 (OAuth 2.0 for native apps), RFC 8628 (device authorization grant).
- Prism Launcher source, commit of 2026-12-20: `launcher/minecraft/auth/AuthFlow.cpp`, `launcher/minecraft/auth/steps/MSAStep.cpp`, `launcher/minecraft/auth/steps/MSADeviceCodeStep.cpp`, `launcher/minecraft/auth/steps/XboxUserStep.cpp`, `launcher/minecraft/auth/steps/XboxAuthorizationStep.cpp`, `launcher/minecraft/auth/steps/LauncherLoginStep.cpp`, `launcher/minecraft/auth/steps/EntitlementsStep.cpp`, `launcher/minecraft/auth/steps/MinecraftProfileStep.cpp`, `Parsers.cpp`, `MinecraftAccount.cpp`, `AccountList.cpp`, `AccountData.cpp`; `launcher/LaunchController.cpp`, `launcher/Application.cpp`, `launcher/ui/dialogs/MSALoginDialog.cpp`, `ProfileSetupDialog.cpp`, `launcher/ui/pages/global/AccountListPage.cpp`, `launcher/net/Request.cpp`, `launcher/minecraft/MinecraftInstance.cpp`, `launcher/launch/LaunchTask.cpp`; commits `475d949a1` (Game Pass), `e8da9ee4f` (429 handling), `8e992a324` and `d35155ca6` (Xbox profile step removed).
- Community: Microsoft Q&A thread of 2026-02-09 on the 403; CmlLib's Microsoft sign-in docs.
