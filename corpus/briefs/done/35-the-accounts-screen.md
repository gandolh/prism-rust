# Task 35: The Accounts screen

**Depends on:** briefs 09 and 14, both in `done/`.

**Builder:** Sonnet: core's accounts (brief 14) and sign-in chain (brief 13) exist and brief 09 set how a screen is built; this is screen behaviour on settled patterns.

**Before you start:** run `brief-board guide`.

## Context

Brief 14 left accounts in core: the account list, refresh tokens in the keyring, the offline rule, the
refresh before a launch and token masking, with the dev CLI's `accounts` commands. Brief 09 left a Play
screen whose account chip says "Not signed in" and, in dev builds, a player-name field. This brief puts
accounts on screen: the Accounts screen, the sign-in dialog with the browser flow and the code
fallback, the sidebar chip, and offline profiles moved from the Play screen into the Accounts list. No
real sign-in is possible until brief 15: a build without the client ID says so
([sign-in.md](../../wiki/sign-in.md), [decisions.md](../../wiki/decisions.md)).

In Prism, read `launcher/ui/pages/global/AccountListPage.cpp` (the list, the offline gate) and
`launcher/ui/dialogs/MSALoginDialog.cpp` (the browser flow and its fallback). Take the behaviour, not
the Qt structure.

## Decisions

- Offline profiles live in one place, the Accounts list. Brief 09's name field leaves the Play screen.
  At the first start of a dev build with no accounts, the app makes an offline profile named from
  `offline_name` and sets it active, so a dev build still plays at once.
- The app passes brief 14's `OfflinePolicy::Always` in `dev-offline` builds and `NeedsOwnedAccount`
  otherwise. Play launches the active account through brief 14's launch wiring.
- The sign-in dialog runs brief 13's browser flow, opening the URL with the `open` crate; "Use a code
  instead" switches to device code, and so does a listener that can't start. A success goes to brief
  14's `add_microsoft`.
- The screen reaches the chain through a small trait in the app, `SignInFlow`: start the browser flow,
  start the code flow, cancel, report progress steps and a result. The app implements it over core's
  `auth`; the tests use a stub. The app never enables core's `fake-services`.
- The add-offline form labels its field "Name". Release builds show the form while an owning account
  exists; brief 30's release scan looks only for its `dev-offline` marker, so no label trips it.
- A failed sign-in shows in brief 09's error view, whose Details hold brief 13's error text. For every
  Xbox refusal that text carries Xbox's code, so a player told the wrong reason can report it.
- Core already writes brief 14's words (no keyring, a full password store, offline mode, sign in again, the release
  refusals), and the screen shows them unchanged. This brief writes only the screen's and the dialog's
  words.

## Files you OWN

- `crates/app/src/screens/accounts.rs` (the screen, the dialog, `SignInFlow` and its adapter over core)
- `crates/app/src/screens/play.rs` (the account part, the name field's removal), the sidebar chip,
  `crates/app/src/main.rs` (the first-start offline profile, the policy), this brief's sentences in
  `crates/app/src/messages.rs`, the toolkit glue for these
- `corpus/wiki/architecture.md` (the app section: the Accounts screen), `corpus/wiki/status.md`,
  `corpus/log.md`

## Files you must NOT touch

`crates/core/`, `crates/cli/`, other screens, the `Cargo.toml` files, `Cargo.lock`, `deny.toml`,
`xtask/`, `LICENSE`, `README.md`.

## What to do

1. Accounts screen: brief 14's notice when there is no keyring; one row per account (name, "Microsoft"
   or "Offline", "Owns Minecraft" or "Sign in again", a mark on the active one) with "Use" and
   "Remove"; "Add Microsoft account"; "Add offline profile" (shown in dev builds; in release builds
   shown only while an owning account exists). The chip shows the active name and kind, or "Not signed
   in"; clicking it opens Accounts.
2. Sign-in dialog: "Sign in with Microsoft in your browser." with "Use a code instead" and Cancel;
   the code view shows the code as large selectable text and "Open the page". Progress: "Checking
   your Xbox profile", "Checking you own Minecraft", "Getting your player name".
3. Play screen: the name field goes; Play uses the active account; brief 14's refusals show in the
   error view.
4. Sentences in `messages.rs`, what happened / what to do, one exhaustive `match` over `auth::Error`:
   - `NotAvailable`, `AppNotRegistered`: "Sign-in isn't available in this build."
   - `AppNotApproved`: "Mojang hasn't approved this build of Prism Rust for sign-in yet." / "Use a
     build that can sign in."
   - `Cancelled`: "Sign-in was cancelled." `Declined`: "Sign-in was declined." `CodeExpired`: "The
     code expired." / "Start again." `Protocol`: "Microsoft's sign-in answered in a way Prism Rust
     doesn't understand." / "Start again. If it keeps happening, copy the details when you report it."
   - Xbox: banned "This account is banned from Xbox, so it can't sign in."; parental "A parent's
     settings block online play for this account." / "Ask a parent to allow it in Microsoft Family.";
     no profile "This account has no Xbox profile yet." / "Sign in once at xbox.com, then try
     again."; terms "This account hasn't accepted Xbox's terms." / "Accept them at xbox.com, then try
     again."; country "Xbox Live isn't offered in this account's country."; age "This account needs
     age verification." / "Follow the steps Microsoft shows at xbox.com."; child "This child account
     isn't in a Microsoft family." / "An adult adds it in Microsoft Family, then try again."; other "Xbox
     refused the sign-in (code <n>)." / "Try again later."
   - `NotOwned`: "This Microsoft account doesn't own Minecraft: Java Edition." / "Sign in with the
     account that bought it."
   - `NoProfileName`: "This account has no Minecraft player name yet." / "Pick one at minecraft.net,
     then add the account again."
   - `RateLimited`: "Microsoft is getting too many sign-in requests." / "Wait a minute and try again."
   - `ServiceDown`: "Microsoft's sign-in service isn't answering." / "Try again later." `SignInAgain`:
     "Your sign-in has expired." / "Sign in again." `Offline`: core's Offline words (brief 01).
   - Remove: "Remove <name> from Prism Rust? You can add it again later." Buttons "Remove", "Keep".
5. Tests, no window, against the `SignInFlow` stub: the browser flow to success, the switch to the
   code, a listener that can't start falling back to the code, cancel, and each failure kind showing
   its words, the Xbox ones with the code in the details; the first-start offline profile made once in a dev build and never in a release build;
   "Add offline profile" in a release build only while an owning account exists.

## Acceptance

- [ ] `cargo xtask check` passes, and the tests above.
- [ ] Linux, WSLg: with `XDG_DATA_HOME` and `XDG_CACHE_HOME` pointing at empty temp folders, a dev
      build started with `--autoplay` (with the argument it takes by then) reaches the title screen by
      brief 07's check, and
      `prism-rust-cli --data-dir <that data folder> accounts list` shows one active offline profile
      named from `offline_name`.
- [ ] Windows: a dev build from `cargo xtask win --build-only --features dev-offline` with `--autoplay`
      still plays on the offline profile made from `offline_name`.
- [ ] `bash corpus/lint.sh` passes.

## Owner steps

- Before the run: the controller tells the owner that the Windows check opens Minecraft, with sound, on
  their desktop.
- In a dev build on the Windows PC: open Accounts, add and remove an offline profile, and press "Add
  Microsoft account" to see "Sign-in isn't available in this build." Say what reads wrong.

## Outcome (2026-12-29)

**The Accounts screen is built, and no real account has signed in through it.** A player sees who plays, adds and removes
accounts, and picks the active one; the chip at the foot of the sidebar shows it and opens the screen. The player-name field
is gone from Play, which now plays as the active account. In a development build that is an offline profile the first start
makes. Without a client ID "Add Microsoft account" says "Sign-in isn't available in this build.", so the sign-in dialog ran
only against a stub and against a local stand-in for Microsoft's services. The first real sign-in is brief 15's.

| Acceptance | |
|---|---|
| `cargo xtask check` passes, and the brief's tests | yes |
| Linux: a development build with `--autoplay` reaches the title screen | yes, with "Minecraft 26.4.1" from two empty folders, on a virtual X display with Mesa's software renderer and no sound. The game's log has `Setting user: Player` and every texture atlas, there was no crash file, and the game ran until it was asked to stop |
| `accounts list` on that data folder | `* b5a231e6  Player: offline`, and `accounts.toml` names it as the active one |
| Windows: the same with `--autoplay` | **not run.** The Windows build and the app's tests there pass |
| The corpus lint passes | yes |

The screens were drawn into memory and looked at, at 1280 x 720 and at 960 x 600, as a development build and as a player's.

**Decided here, where the brief was silent:**

- A row can say a third thing, "Doesn't own Minecraft". Core keeps such an account, and it can't play.
- A browser that doesn't open leads to the code, as a listener that can't start does.
- While the code is on its way the dialog says "Asking Microsoft for a code."; with it, "Open <page> and enter this code:".
- Each sign-in has a number. What an older one still reports is ignored, so a cancelled one can't add an account.
- Starting a game ends a sign-in that waits for the player. One that is past the browser finishes first.
- Play is off while an account is added or removed, and accounts can't be changed while a game is being started.
- A start's warnings had no place on the Play screen; they went to the log. They now stand in the strip at its foot, three at
  most, until the next start: when they come up the window is about to go, so they are read after the game.
- A refusal on Play goes when the accounts change, since what it asked for may be done.
- The first profile is made only when there is no `accounts.toml`. So one that the player removed stays away, and a player's
  build never makes one.
- `offline_name` is read for that first profile and for nothing else. It stays in `settings.toml`.
- The error the `open` crate gives isn't logged, only its kind: its text holds the address, and that holds the client ID.

**Files beside the brief's list:** `app.rs`, `job.rs`, `screens/mod.rs`, and in `ui/` the new `accounts.slint`, `controls.slint`
(the error panel moved there from `play.slint`, so that both screens draw the same one), `main.slint`, `play.slint` and
`sidebar.slint`.

**Tests changed on purpose:** those of the name field went with it. The walk through the window by keyboard has one stop more,
the chip. The state tests of Play run in a player's build too.

**Seen and left:** "Sign in again" on a row is only text; the way there is "Add Microsoft account", which finds the account
again and keeps its place.
