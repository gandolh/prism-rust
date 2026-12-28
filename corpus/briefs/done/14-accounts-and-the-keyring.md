# Task 14: Accounts and the keyring

**Depends on:** briefs 09 and 13, both in `done/`.

**Builder:** Opus: tokens, the OS keyring on three systems and the rule Mojang's review checks; mistakes leak a token or let a release play without an owned account.

**Before you start:** run `brief-board guide`.

## Context

Brief 13 left the sign-in chain in core, proven against the fake in `crates/core/src/auth/fake.rs`.
Brief 09 left an app that plays through core's `launch::play`. This brief adds accounts to core and
the dev CLI: several accounts with one active, refresh tokens in the OS keyring, the refresh before a
launch with the offline fallback, the release rule for offline profiles and token masking
([decisions.md](../../wiki/decisions.md), [sign-in.md](../../wiki/sign-in.md) "Storage and several
accounts" and "Offline profiles"). Brief 35 puts it on screen: the Accounts screen, the sign-in dialog
and the sidebar chip. Until then the app plays as brief 09 left it. No real sign-in is possible until
brief 15: everything is proven against the fake and on Windows' Credential Manager.

In Prism, read `launcher/minecraft/auth/AccountList.cpp` (`addAccount` replacing a known profile,
`anyAccountIsValid`), `launcher/minecraft/auth/MinecraftAccount.cpp` (when to refresh),
`launcher/ui/pages/global/AccountListPage.cpp` (the offline gate) and `launcher/LaunchController.cpp`
(launching offline when the network is down). Prism keeps tokens in a plain file; we don't.

## Decisions

- `accounts.toml` in the data folder: `format_version = 1`, `active`, and per account `id` (8 hex
  characters, random), `kind` (`microsoft` or `offline`), `name`, `uuid`, and for Microsoft accounts
  `owns_game`, `checked_at`, `client_id_hash` (the first 16 hex of SHA-256 of the client ID, so the
  ID itself is never written) and `secret_parts`. Written with brief 01's `write_atomic`.
- Adding a Microsoft account whose UUID is listed replaces it (Prism). An account that doesn't own
  the game or has no player name isn't added. Removing deletes the keyring entries and the record.
- `crates/core/src/auth/secret_store.rs`: a `SecretStore` trait (`get`, `set`, `delete`) with
  `KeyringStore` (the `keyring` crate, service `PrismRust`, calls in `spawn_blocking`) and
  `MemoryStore`. Only the refresh token is stored; Minecraft tokens stay in memory.
- Split: parts of 1,000 characters at keys `<id>`, `<id>.1`, `<id>.2`, under the 1,280 UTF-16
  characters Windows' 2,560-byte cap allows, on every system so one path is tested. A shorter new
  token deletes the extra old parts. The log says "refresh token stored: <n> characters in <k>
  parts" and nothing more; brief 15 reads that line.
- No keyring (a probe write, read and delete fails, as under WSL): `MemoryStore` for the session, and
  `AccountList::keyring_available()` says so, for brief 35's notice. Never a file.
- A full keyring is its own case. Windows Credential Manager refuses a write with error 8
  (`ERROR_NOT_ENOUGH_MEMORY`) once the player's store is full, often of entries the Xbox app left
  ([horizon-2026-12.md](../../wiki/horizon-2026-12.md)). `SecretStore`'s error has a `Full` kind, found
  by walking the error's sources for that code, on Windows only; if the `keyring` crate hides the code,
  the write-failed sentence stays and the outcome note says so. The probe can fail this way too: also
  `MemoryStore`, with the full-store sentence instead of "no password store".
- `OfflinePolicy::{Always, NeedsOwnedAccount}`, passed in: the dev CLI and `dev-offline` builds pass
  `Always`; release builds pass `NeedsOwnedAccount`, checked when an offline profile is added and
  again at launch from the saved `owns_game`, so removing the last owning account locks offline play.
- Before a launch with a Microsoft account, inside the launch job (`Stage::Preparing`): refresh when no
  Minecraft token is in memory or under 12 hours remain, and save `Refreshed.refresh_token` whenever
  there is one, before looking at the result (a refresh that failed at Xbox changed it too). The log says
  how long the refresh took, in milliseconds: brief 15 reads it. A stored `client_id_hash` that doesn't match this build marks the account "Sign in again". Network down
  or service down with `owns_game` true: launch in offline mode with the saved name and UUID and say
  so. `SignInAgain` marks the account and stops; `NotOwned` on a refresh sets `owns_game` to false and
  stops.
- Brief 07's `LaunchProfile` gains `Account { id }` beside `Offline { name }`, so today's callers
  compile unchanged; the app keeps brief 09's player-name field until brief 35.
- Masking: 14 is the first brief to put a real token on the game's command line. Brief 07's
  `LaunchCommand::redacted()` and the game's `logs/launcher-output.log` both replace the access token
  with `<ACCESS TOKEN>`, `token:<...>:<...>` with `<SESSION ID>` and the profile UUID, with and without
  dashes, with `<PROFILE ID>` (Prism's words; `redacted()`'s `<token>` becomes `<ACCESS TOKEN>`).
- Core raises this brief's player words itself, so the dev CLI and the app (brief 35) show the same
  text: launch refusals are Invalid with the sentence as context (brief 01's `Error::sentence()`); the
  offline-mode warning is a launch job event; the keyring warnings come back as strings beside the
  results of `AccountList::load` and `add_microsoft`.
- The dev CLI gets `accounts list` (id, name, kind, owns the game, a mark on the active one),
  `accounts add-offline <name>`, `accounts use <id>`, `accounts remove <id>` and `accounts
  keyring-check`, which stores a 3,000-character dummy secret through the real store, reads it back,
  deletes it, and prints "Keyring: works (3 parts)" or the no-keyring sentence. Each takes the data lock.

## Files you OWN

- `crates/core/src/auth/accounts.rs`, `crates/core/src/auth/secret_store.rs`, their tests
- `crates/core/src/launch/`: the account in the launch job, the refresh, the masking (in
  `crates/core/src/launch/game_log.rs` and wherever the command line is logged)
- `crates/cli/src/cmd/accounts.rs`, its line in `crates/cli/src/main.rs`, `crates/cli/tests/accounts.rs`
- Root `Cargo.toml`, `crates/core/Cargo.toml`, `Cargo.lock`: `keyring` 4.2.0 as engineering.md lists
  it; `deny.toml`: allowlist entries its tree needs, each named in the outcome note
- `corpus/wiki/sign-in.md` (what the keyring check showed), `corpus/wiki/architecture.md` (the 14
  row), `corpus/wiki/status.md`, `corpus/log.md`

## Files you must NOT touch

`crates/core/src/auth/` files brief 13 wrote, beyond calling them; other core modules; `crates/app/`;
other dev CLI commands; `xtask/`, `LICENSE`, `README.md`.

## What to do

1. `secret_store.rs`, then `accounts.rs` (`AccountList::{load, save, add_microsoft, add_offline,
   remove, set_active, active, can_use_offline, keyring_available}`), then the launch wiring and the
   masking.
2. The `accounts` commands.
3. Sentences, raised by core:
   - No keyring (a warning when the list loads): "This computer has no password store, so Prism Rust
     can't remember your sign-in. You'll sign in again next time you open it." Keyring write failed:
     "Couldn't save your sign-in in the system's password store. You'll sign in again next time you
     open it." Full: "Windows' password store is full, so your sign-in can't be saved. You'll sign in
     again next time you open Prism Rust. To fix it, open Credential Manager, then Windows Credentials,
     and remove entries you no longer use."
   - Offline mode at launch (a warning): "Couldn't reach Microsoft, so the game starts in offline mode.
     Singleplayer works; online servers will refuse you."
   - `SignInAgain` or another build's ID at launch: "Your sign-in for <name> has expired. Sign in again
     in Accounts."
   - Release, no account at launch: "Add your Microsoft account in Accounts to play." Offline locked:
     "Offline profiles need a Microsoft account that owns Minecraft."
4. Tests, with `MemoryStore` and the fake: the split at 999, 1,000, 1,001 and 3,000 characters and a
   shorter replacement; add, replace by UUID, remove, switch; the offline rule both ways, including
   removing the last owning account; refresh at 11 and 13 hours left; the other-build hash; offline
   mode on a fake that is down; a store that refuses writes gives the write-failed warning;
   a full store gives the full-store one, on a write and on the probe; a refresh that fails at Xbox still
   saves the new refresh token; masking in
   the output file and the log with fake tokens; the `accounts` commands against a temp `--data-dir`.

## Acceptance

- [ ] `cargo xtask check` passes, and the tests above.
- [ ] Windows: `cargo xtask win accounts keyring-check` prints "Keyring: works (3 parts)",
      and `cmdkey /list` shows no `PrismRust` entry afterwards. WSL prints the no-keyring sentence.
- [ ] Linux: `accounts add-offline Steve` then `accounts list` against an empty `--data-dir` shows Steve
      active; `accounts remove <id>` leaves the list empty.
- [ ] `bash corpus/lint.sh` passes.

## Outcome (2026-12-28)

**Core has accounts, and the dev CLI shows them. No real account has signed in:** every token here was made up, and the first
real one is brief 15's. The app plays as before, until brief 35.

| Acceptance | |
|---|---|
| `cargo xtask check` passes, and the brief's tests | yes: 17 tests in `crates/core/tests/accounts.rs`, 2 in `launch.rs` there, 3 in `crates/cli/tests/accounts.rs`, 3 beside the code |
| Windows: `cargo xtask win accounts keyring-check` | "Keyring: works (3 parts)", exit code 0. `cmdkey /list` then lists 23 targets and none with `PrismRust` in it. The account tests pass there too, with a store in memory |
| WSL prints the no-keyring sentence | yes, exit code 1. There is a message bus and nothing on it called `org.freedesktop.secrets` |
| Linux: add Steve, list, remove | `* 4664731c  Steve: offline`, then "No accounts yet." |
| The corpus lint passes | yes |

**The public API of core (`auth::accounts`), for brief 35:**

```rust
AccountList::load(&DataPaths, ChainConfig, OfflinePolicy, impl SecretStore) -> Result<LoadedAccounts { accounts, warnings }, Error>
accounts.list() -> Vec<Account>            // Account { id, name, uuid, kind }; a Microsoft kind has owns_game, checked_at, needs_sign_in
accounts.active() -> Option<Account>
accounts.active_profile() -> Result<LaunchProfile, Error>          // the error is "Add your Microsoft account in Accounts to play."
accounts.can_use_offline() -> bool         accounts.keyring_available() -> bool
accounts.add_microsoft(SignedIn) -> Result<Added { account, warning }, Error>
accounts.add_offline(&str) -> Result<Account, Error>
accounts.set_active(&str), accounts.remove(&str) -> Result<(), Error>                       // load, add, set and remove are async
launch::play_with_accounts(PlayRequest, &AccountList, &DataPaths, &Client, &Handle) -> JobHandle<RunningGame>
```

The store for a real program is `auth::secret_store::KeyringStore`. Every warning is a sentence to show as it stands. Load the
list once, on a worker, under the data lock, and keep it: the Minecraft tokens and an unsaved sign-in live in it. A clone is the
same list. `play` still takes an offline name; `LaunchProfile::Account` plays only through `play_with_accounts`, which also puts
the offline rule in front of `LaunchProfile::Offline`.

**Decided here, where the brief was silent:**

- The first account becomes the active one, and later ones don't (Prism). When the active one is removed, the first one left
  takes over, so that a player who has an account can always press Play.
- "Sign in again" is a saved sign-in that isn't there: `secret_parts = 0` in the file. Another build's client ID is never
  written down as a fault, so the build it belongs to goes on using it.
- A build without a client ID says "Sign-in isn't available in this build." at launch, not that the sign-in expired.
- Too many requests (429) counts as a service that is down: an owner plays in offline mode.
- A launch that is cancelled lets its refresh finish, so the new refresh token is saved. Two launches share one refresh.
- An account that doesn't own the game stops a launch with "This Microsoft account doesn't own Minecraft: Java Edition. Sign
  in with the account that bought it.", brief 35's words for it.
- When the store refuses at once, the refresh token from before stays in it and may still work. When it refuses halfway, what is
  left of the two is deleted.
- An account whose keyring entries can't be deleted stays in the list, and the player is asked to try again.
- `accounts.toml` that can't be read becomes `accounts.toml.broken`; one from a newer version is left as it is.

**The `keyring` crate hides the type of a full store's error,** but not its number: the text says "Windows error code 8", and core
compares that text on Windows. A store that is really full wasn't tried.

**Files beside the brief's list:** one line in `crates/app/src/app.rs`, which took every launch profile for an offline one and no
longer compiled; `crates/core/tests/launch.rs`, for the new field of `LaunchCommand` and two tests; the README and
`docs/getting-started.md`, whose lists of commands were older than `installation`. `accounts.rs` became `accounts/` with
`file.rs` in it. `deny.toml` needed no new entry.

**Not covered:** Java's own crash report (`hs_err_pid<n>.log`) can hold the game's command line, token included. Java writes it
into the game's folder and no file of ours repeats it, but a player who sends it to somebody sends the token with it. Prism
also never refreshes an account while its game runs. Here nobody can start a second game yet, because the window is gone.
