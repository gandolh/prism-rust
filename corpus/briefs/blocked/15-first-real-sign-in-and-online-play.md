# Task 15: First real sign-in and online play

**Blocked by:** Mojang's approval of the Azure app

**Depends on:** briefs 14 and 35, both in `done/`. Brief 32 is optional: joining a local server needs
it in `done/`.

**Builder:** Opus: the first contact with the live sign-in services, where the open questions in sign-in.md get settled and any fix touches token handling.

**Before you start:** run `brief-board guide`.

## Context

Briefs 13, 14 and 35 built the sign-in chain, the keyring and the Accounts screen, all proven against
a local fake, because Mojang must approve a launcher's Azure app before the Minecraft login answers
anything but 403 ([sign-in.md](../../wiki/sign-in.md), "The owner's steps"). This brief starts when
the owner reports the approval. It builds with the approved client ID, makes the first real sign-in
on Windows, joins an online-mode server, and settles what sign-in.md could only guess: the scope
string, which login pair stays, and how long a refresh token is. At the end a release-like build can
sign in, play online, and stay signed in across restarts.

In Prism, read `launcher/minecraft/auth/steps/MSAStep.cpp` (its scope string) and
`launcher/minecraft/auth/steps/LauncherLoginStep.cpp` (its login pair).

## Decisions

- An attended session: steps 2 to 6 need the owner at the Windows PC, so the controller starts this
  brief only when the owner says they're ready, and the builder waits for each answer.
- The client ID reaches the build only through the environment: the owner starts the builder's
  session with `PRISM_RUST_MSA_CLIENT_ID` exported. Check it with `test -n`, never echo it, and stop
  if it is missing. It goes in no file, commit, log line or outcome note. If brief 04's route
  compiles on the Windows side, pass the variable across with `WSLENV`.
- Two Windows builds through `cargo xtask win`, both with the ID, in its Windows dev folder: the dev
  CLI, and the app without `dev-offline` (release-like, so the offline rule is the release one).
- First the dev CLI's `sign-in` (device code: the owner types the code), then the app's browser flow.
  The CLI's line gives ownership and the refresh token's length; the app's "refresh token stored"
  log line gives the length and the parts.
- If the token reply has no `refresh_token`, switch the default scope to Prism's
  `XboxLive.SignIn XboxLive.offline_access`, rebuild, and sign in again.
- Prism's login pair (`/launcher/login`, `/entitlements/license`) is tried first. If it is refused,
  try the wiki's pair with `--login-api xbox`. The pair that works stays; the other pair's code, its
  fake routes and the switch go. If both work, Prism's stays: it is the one Prism adopted for Game
  Pass players.
- Step 4 still answering 403 "Invalid app registration" means the approval isn't in effect: stop and
  report, change nothing.
- Nothing personal is recorded: no player name, gamertag, email, server address or token prefix in
  the outcome note, the wiki or a commit. The note says the name matched, not what it was.
- The join target is the owner's pick: a public online-mode server, or, if brief 32 is in `done/`, a
  local server with `online-mode=true` joined from brief 32's Servers screen.

## Files you OWN

- `crates/core/src/auth/` (fixes, the settled scope and login pair, removing the other pair),
  `crates/core/src/auth/fake.rs`, their tests
- `crates/cli/src/`: removing `--login-api`
- `corpus/wiki/sign-in.md` (the results, dated), `corpus/wiki/open-questions.md` ("The Mojang
  approval"), `corpus/wiki/status.md`, `corpus/log.md`

## Files you must NOT touch

`crates/app/` beyond a fix the real sign-in proves necessary (name it in the outcome note), other
core modules, `xtask/`, `deny.toml`, `LICENSE`, `README.md`.

## What to do

1. Check the variable and build both Windows binaries (`cargo xtask win --build-only`).
2. Run `cargo xtask win sign-in`; the owner types the code it prints and signs in with the account
   that owns the game. Read the result: owns Minecraft, the length line, or the error and its kind.
3. Settle the scope and the login pair as above; rerun until the CLI signs in.
4. The owner opens the app, adds the account through the browser, and presses Play. The game starts
   signed in; the owner joins the chosen server.
5. The owner closes the app, opens it again and presses Play without signing in: the refresh token
   came back from Credential Manager and refreshed. For this first Play after a start, and for step 4's,
   read two times from the launcher's log: how long the refresh took (brief 14 logs it), and from Play to
   the game's process.
6. In the release-like build, check the offline rule with the owner: "Add offline profile" appears
   only while the owning account is listed, and after removing that account an offline profile won't
   start ("Offline profiles need a Microsoft account that owns Minecraft.").
7. Check token hygiene: the launcher's logs and the game's output files hold no `eyJ` (the start of
   every Minecraft token, a JWT) and no `token:` session string; where the game printed them,
   `<ACCESS TOKEN>` and `<SESSION ID>` stand in their place. Look at the game's own `logs/latest.log` too, which
   nothing of ours opens or sends: if a token is in it, file a todo.
8. Record in sign-in.md, dated: the scope that returned a refresh token, the login pair that stays,
   the refresh token's length in characters and the keyring parts it took, any XErr or error kind
   seen, and whether the 1,000-character split was needed. Mark the guesses this settles as checked.
   Record step 5's times beside them. If a refresh took over a second, the outcome note asks the
   controller for a brief that refreshes when the app opens instead of at Play; this one doesn't change it.
   Mark "The Mojang approval" in open-questions.md as answered.

## Acceptance

- [ ] `cargo xtask check` passes after the scope and pair changes.
- [ ] A real sign-in on Windows through the dev CLI and through the app, both by the owner.
- [ ] The owner joined an online-mode server from the app, and the game's `logs/latest.log` shows the
      connection with no "Invalid session" or "Failed to verify username" disconnect.
- [ ] After a restart the app plays without a new sign-in.
- [ ] The grep in step 7 finds nothing; its command and counts are in the outcome note.
- [ ] sign-in.md holds the measured refresh-token length, the settled scope and pair, and how long the
      refresh took on the first Play after a start.
- [ ] `bash corpus/lint.sh` passes.

## Owner steps

- Start the builder's session with `PRISM_RUST_MSA_CLIENT_ID` exported (not in any file inside the
  repo).
- Sign in with the Microsoft account that owns the game: once with the dev CLI's code, once in the
  app's browser.
- Pick an online-mode server, join it from the app, and say whether it worked.
- Close and reopen the app, press Play, and say whether it asked you to sign in again.
