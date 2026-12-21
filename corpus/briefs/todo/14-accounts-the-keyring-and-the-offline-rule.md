# Task 14: Accounts, the keyring and the offline rule

**Depends on:** briefs 09 and 13, both in `done/`.

**Builder:** Opus: tokens, the OS keyring on three systems and the rule Mojang's review checks; mistakes leak a token or let a release play without an owned account.

**Before you start:** run `brief-board guide`.

## Context

Brief 13 left the sign-in chain in core, proven against the fake in `crates/core/src/auth/fake.rs`.
Brief 09 left a Play screen whose account chip says "Not signed in" and, in dev builds, a player-name
field. This brief adds accounts: the Accounts screen, several accounts with one active, refresh tokens
in the OS keyring, the refresh before a launch, and the release rule for offline profiles
([decisions.md](../../wiki/decisions.md), [sign-in.md](../../wiki/sign-in.md) "Storage and several
accounts" and "Offline profiles"). No real sign-in is possible until brief 15: a build without the
client ID says so, and everything else is proven against the fake and on Windows' Credential Manager.

In Prism, read `launcher/minecraft/auth/AccountList.cpp` (`addAccount` replacing a known profile,
`anyAccountIsValid`), `launcher/minecraft/auth/MinecraftAccount.cpp` (when to refresh),
`launcher/ui/pages/global/AccountListPage.cpp` (the offline gate), `launcher/ui/dialogs/MSALoginDialog.cpp`
and `launcher/LaunchController.cpp` (launching offline when the network is down). Prism keeps tokens
in a plain file; we don't.

## Decisions

- `accounts.toml` in the data folder: `format_version = 1`, `active`, and per account `id` (8 hex
  characters, random), `kind` (`microsoft` or `offline`), `name`, `uuid`, and for Microsoft accounts
  `owns_game`, `checked_at`, `client_id_hash` (the first 16 hex of SHA-256 of the client ID, so the
  ID itself is never written) and `secret_parts`. Written with brief 01's `write_atomic`.
- Adding a Microsoft account whose UUID is listed replaces it (Prism). Not owned or no player name:
  nothing is added. Removing deletes the keyring entries and the record.
- `crates/core/src/auth/secret_store.rs`: a `SecretStore` trait (`get`, `set`, `delete`) with
  `KeyringStore` (the `keyring` crate, service `PrismRust`, calls in `spawn_blocking`) and
  `MemoryStore`. Only the refresh token is stored; Minecraft tokens stay in memory.
- Split: parts of 1,000 characters at keys `<id>`, `<id>.1`, `<id>.2`, under the 1,280 UTF-16
  characters Windows' 2,560-byte cap allows, on every system so one path is tested. A shorter new
  token deletes the extra old parts. The log says "refresh token stored: <n> characters in <k>
  parts" and nothing more; brief 15 reads that line.
- No keyring (a probe write, read and delete fails, as under WSL): `MemoryStore` for the session, and
  the Accounts screen says so. Never a file.
- `OfflinePolicy::{Always, NeedsOwnedAccount}`, passed in: the dev CLI and `dev-offline` builds pass
  `Always`; release builds pass `NeedsOwnedAccount`, checked when an offline profile is added and
  again at launch from the saved `owns_game`, so removing the last owning account locks offline play.
- One place for offline profiles: the Accounts list. Brief 09's name field leaves the Play screen; at
  the first start of a dev build with no accounts, an offline profile named from `offline_name` is
  made and set active, so a dev build still plays at once.
- Before a launch with a Microsoft account: refresh when no Minecraft token is in memory or under 12
  hours remain, and save the rotated refresh token at once. A stored `client_id_hash` that doesn't
  match this build marks the account "Sign in again". Network down or service down with
  `owns_game` true: launch in offline mode with the saved name and UUID and say so. `SignInAgain`
  marks the account and stops; `NotOwned` on a refresh sets `owns_game` to false and stops.
- Masking: 14 is the first brief to put a real token on the game's command line. Brief 07's
  `LaunchCommand::redacted()` and the game's `logs/launcher-output.log` both replace the access token
  with `<ACCESS TOKEN>`, `token:<...>:<...>` with `<SESSION ID>` and the profile UUID, with and without
  dashes, with `<PROFILE ID>` (Prism's words; `redacted()`'s `<token>` becomes `<ACCESS TOKEN>`).
- The sign-in dialog runs brief 13's browser flow, opening the URL with the `open` crate; "Use a code
  instead" switches to device code, and so does a listener that can't start.
- The dev CLI gets `accounts keyring-check`: stores a 3,000-character dummy secret through the real
  store, reads it back, deletes it, and prints "Keyring: works (3 parts)" or the no-keyring sentence.

## Files you OWN

- `crates/core/src/auth/accounts.rs`, `crates/core/src/auth/secret_store.rs`, their tests
- `crates/core/src/launch/`: the account in the launch job, the refresh, the masking (in
  `crates/core/src/launch/game_log.rs` and wherever the command line is logged)
- `crates/cli/src/`: `accounts keyring-check`
- `crates/app/src/screens/accounts.rs`, `crates/app/src/screens/play.rs` (the account part, the name
  field's removal), the sidebar chip, this brief's sentences in `crates/app/src/messages.rs`, the
  toolkit glue for these
- Root `Cargo.toml`, `crates/core/Cargo.toml`, `Cargo.lock`: `keyring` 4.2.0 as engineering.md lists
  it; `deny.toml`: allowlist entries its tree needs, each named in the outcome note
- `corpus/wiki/sign-in.md` (what the keyring check showed), `corpus/wiki/architecture.md`,
  `corpus/wiki/status.md`, `corpus/log.md`

## Files you must NOT touch

`crates/core/src/auth/` files brief 13 wrote, beyond calling them; other core modules; other screens;
`xtask/`, `LICENSE`, `README.md`.

## What to do

1. `secret_store.rs`, then `accounts.rs` (`AccountList::{load, save, add_microsoft, add_offline,
   remove, set_active, active, can_use_offline}`), then the launch wiring and the masking.
2. Accounts screen: a notice when there is no keyring; one row per account (name, "Microsoft" or
   "Offline", "Owns Minecraft" or "Sign in again", a mark on the active one) with "Use" and "Remove";
   "Add Microsoft account"; "Add offline profile" (shown in dev builds; in release builds shown only
   while an owning account exists). The chip shows the active name and kind, or "Not signed in";
   clicking it opens Accounts.
3. Sign-in dialog: "Sign in with Microsoft in your browser." with "Use a code instead" and Cancel;
   the code view shows the code as large selectable text and "Open the page". Progress: "Checking
   your Xbox profile", "Checking you own Minecraft", "Getting your player name".
4. Sentences in `messages.rs`, what happened / what to do:
   - `NotAvailable`, `AppNotRegistered`: "Sign-in isn't available in this build."
   - `AppNotApproved`: "Mojang hasn't approved this build of Prism Rust for sign-in yet." / "Use a
     build that can sign in."
   - `Cancelled`: "Sign-in was cancelled." `Declined`: "Sign-in was declined." `CodeExpired`: "The
     code expired." / "Start again."
   - Xbox: banned "This account is banned from Xbox, so it can't sign in."; parental "A parent's
     settings block online play for this account." / "Ask a parent to allow it in Microsoft Family.";
     no profile "This account has no Xbox profile yet." / "Sign in once at xbox.com, then try
     again."; terms "This account hasn't accepted Xbox's terms." / "Accept them at xbox.com, then try
     again."; country "Xbox Live isn't offered in this account's country."; age "This account needs
     age verification." / "Follow the steps Microsoft shows at xbox.com."; child "This child account
     isn't in a Microsoft family." / "An adult adds it to a family, then try again."; other "Xbox
     refused the sign-in (code <n>)." / "Try again later."
   - `NotOwned`: "This Microsoft account doesn't own Minecraft: Java Edition." / "Sign in with the
     account that bought it."
   - `NoProfileName`: "This account has no Minecraft player name yet." / "Pick one at minecraft.net,
     then add the account again."
   - `RateLimited`: "Microsoft is getting too many sign-in requests." / "Wait a minute and try again."
   - `ServiceDown`: "Microsoft's sign-in service isn't answering." / "Try again later."
   - `SignInAgain`, other build's ID: "Your sign-in for <name> has expired." / "Sign in again in
     Accounts."
   - No keyring: "This computer has no password store, so Prism Rust can't remember your sign-in." /
     "You'll sign in again next time you open it." Keyring write failed: "Couldn't save your sign-in
     in the system's password store." / the same second sentence.
   - Offline mode at Play: "Couldn't reach Microsoft, so the game starts in offline mode." /
     "Singleplayer works; online servers will refuse you."
   - Release, no account at Play: "Add your Microsoft account in Accounts to play." Offline locked:
     "Offline profiles need a Microsoft account that owns Minecraft."
   - Remove: "Remove <name> from Prism Rust? You can add it again later." Buttons "Remove", "Keep".
5. Tests, with `MemoryStore` and the fake: the split at 999, 1,000, 1,001 and 3,000 characters and a
   shorter replacement; add, replace by UUID, remove, switch; the offline rule both ways, including
   removing the last owning account; refresh at 11 and 13 hours left; the other-build hash; offline
   mode on a fake that is down; masking in the output file and the log with fake tokens; the
   Accounts screen's state machine with a fake sign-in (browser, switch to code, each failure); and
   every `auth::Error` kind having words (an exhaustive `match`).

## Acceptance

- [ ] `cargo xtask check` passes, with and without `dev-offline`, and the tests above.
- [ ] Windows: `cargo xtask win accounts keyring-check` prints "Keyring: works (3 parts)",
      and `cmdkey /list` shows no `PrismRust` entry afterwards. WSL prints the no-keyring sentence.
- [ ] Windows: a dev build with `--autoplay` still plays on the offline profile made from
      `offline_name`.
- [ ] `bash corpus/lint.sh` passes.

## Owner steps

- In a dev build on the Windows PC: open Accounts, add and remove an offline profile, and press "Add
  Microsoft account" to see "Sign-in isn't available in this build." Say what reads wrong.
