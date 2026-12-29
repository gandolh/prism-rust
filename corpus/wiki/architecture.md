---
summary: How Prism Rust is put together, as planned on 2026-12-21 before any code - the Cargo workspace (prism-rust-core, prism-rust-cli, prism-rust, xtask) and why the core never links a UI toolkit; the module map with the brief that creates each module; the job model (commands in, a progress watch and an event channel out, a cancel token); the installation and server files; build-time secrets, endpoints and the User-Agent; the check commands. Every brief's Files-you-OWN list comes from this page. Read before adding a module, a file format, a job or a command.
updated: 2026-12-29
---

# Architecture

Planned on 2026-12-21; [status.md](status.md) says which briefs are built. Crate choices and the
patterns behind them are in [engineering.md](engineering.md). Where this page and the code disagree
after a brief lands, the code wins and this page is corrected in the same commit.

## Workspace

```text
Cargo.toml            workspace: edition 2024, resolver 3, shared dependencies and lints
rust-toolchain.toml   channel "1.100.1" (stable on 2026-12-21); rust-version says the same
deny.toml             cargo-deny: advisories, licenses, bans, sources
crates/core/          package prism-rust-core: every launcher rule, no UI, no printing
crates/cli/           package prism-rust-cli, binary prism-rust-cli: the dev CLI over core
crates/app/           package prism-rust, binary prism-rust: the window; the only crate that links the toolkit
xtask/                cargo xtask check | fast | fixtures | win | dist
```

The core package is never named plain `core`: that name shadows Rust's own `core` crate. Tests and
the dev CLI drive exactly the code the app drives, so `cargo test -p prism-rust-core` never compiles
a toolkit, and the toolkit stays swappable.

## Core modules and the brief that creates each

| Module (in `crates/core/src/`) | Holds | Brief |
|---|---|---|
| `paths.rs`, `settings.rs`, `error.rs`, `fs.rs`, `lock.rs`, `logs.rs` | data folder and portable mode, `settings.toml`, error kinds and their player words (`ErrorKind::sentence()`, the one copy both binaries print), atomic writes with a `.bak` and renames and deletes that retry, the one-launcher lock, the launcher's daily log files and the panic hook | 01 |
| `task.rs`, `net/` (`client.rs`, `download.rs`, `verify.rs`), `endpoints.rs`, `build_info.rs` | jobs, progress, cancel and every job `Stage` (`InstallingLoader` included, so no later brief edits `task.rs`); the HTTP client, the User-Agent and the download engine; base URLs; build-time values | 02 |
| `platform.rs`, `meta/` (`manifest.rs`, `version.rs`, `rules.rs`, `merge.rs`, `cache.rs`) | `Platform { os, arch }` passed as a value (never `cfg!`, so Linux tests cover Windows); Mojang's manifest, version JSON, rules, `inheritsFrom` merge, cached metadata | 03 |
| `install/` (`plan.rs`, `libraries.rs`, `natives.rs`, `assets.rs`, `client_jar.rs`, `logging.rs`) | everything a version needs on disk | 05 (1.13 and newer), 12 (1.7.10 to 1.12.2) |
| `java/` (`index.rs`, `manifest.rs`, `install.rs`) | Mojang's Java runtimes | 06 |
| `launch/` (`mod.rs`, `args.rs`, `classpath.rs`, `offline.rs`, `process.rs`, `game_log.rs`) | the launch job and `LaunchProfile`, arguments, classpath, the offline profile (`offline_uuid`), spawning, reading the game's output | 07 (legacy arguments: 12) |
| `installation/` (`model.rs`, `store.rs`, `resolve.rs`, `memory.rs`); the running-game registry in `launch/` (`mod.rs`) | installations and their components; `InstallationStore` (`list`, `get`, `create`, `create_with_loader`, `update`, `delete`, `game_folder`), the one way to their files; `loader()` and `set_loader()`, which keep one loader at most, right after the game; `resolve_version(&Installation)`, with the loader's profile merged in; the automatic memory; `launch::is_running(installation_id)`, set at spawn and cleared when `wait()` returns | 10 |
| `launch/crash.rs` | crash detection and the plain-words reason | 11 |
| `auth/` (`mod.rs`, `error.rs`, `http.rs`, `msa.rs`, `loopback.rs`, `xbox.rs`, `minecraft.rs`, `chain.rs`) | the sign-in chain: `Secret` and `ChainConfig`; why a sign-in failed; the calls and their 429 waits, on an HTTP client that follows no redirect; Microsoft by browser, code or refresh token; the redirect listener; steps 2 to 6 and their order | 13 |
| `auth/fake.rs`, behind the core feature `fake-services` | the sign-in services for tests, with every refusal. Core's and the dev CLI's tests turn the feature on by themselves; the app never does | 13 |
| `auth/accounts/` (`mod.rs`, `file.rs`), `auth/secret_store.rs`; `launch/` (`account.rs`, `mask.rs`) | `AccountList`, the one way to the accounts: `accounts.toml`, the active account, the offline rule, signing in again before a launch, the player's sentences; the `SecretStore` trait with the system's keyring or memory behind it; who a launch plays as; hiding tokens in the log and the game's output (the Accounts screen is the app's) | 14 |
| `loader/` (`mod.rs`, `fabric_like.rs`) | what every loader brief goes through: `LoaderKind`, `support` (which ones this build installs, for a client or a server), `versions` and `default_version`, `install` and `stored_profile`, `accepted_mod_loaders`, and the player's sentences; Fabric and Quilt behind them. A new loader adds its arms there, and `resolve_version`, the launch job and the app's form need no change | 16 |
| `mods/` (`mod.rs`, `jar_meta.rs`, `folder.rs`) | what a mod's jar says about itself (`ModInfo`, `Fit`); `ModStore` (`list`, `set_enabled`, `remove`, `add_file`), the one way to an installation's `mods/` folder, which refuses every change while its game runs; `add_file` asks (`Question`) before it writes, and later briefs install downloaded jars through it; `accepted_loaders`, `doubles` | 17 |
| `modplatform/` (`mod.rs`, `file_name.rs`), `modplatform/modrinth/` (`api.rs`, `install.rs`); `net/` (`files_cache.rs`, the `use_files_cache` hook in `download.rs`) | `Modrinth`, the one way to its API; `ModInstaller` (`plan_install`, then `run_install`, all or nothing); `safe_file_name` and `is_device_name`, which every file name from a mod site goes through; the files cache, so a mod file downloads once ([mod-platforms.md](mod-platforms.md)) | 18 |
| `modplatform/modrinth/mrpack.rs` | Modrinth modpacks: `read_index` and `plan`, which check a file anybody can have made; `PackInstaller` (`versions`, `fetch` or `open`, then `install`, all or nothing); `delete_unfinished`, which every start of the app calls ([mod-platforms.md](mod-platforms.md)) | 19 |
| `loader/forge/` (`versions.rs`, `installer.rs`, `processors.rs`) | installing Forge 1.17 and newer and every NeoForge (installer spec 1): version lists, the installer, the processors and their marker | 20 |
| `launch/args.rs`, `launch/classpath.rs`, `launch/process.rs` (changes only) | playing Forge and NeoForge: loader placeholders, the vanilla jar under the merged name, the `@argfile` on Windows | 31 |
| `loader/forge/spec0.rs` | Forge 1.13 to 1.16.5 | 21 |
| `loader/forge/legacy.rs` | Forge 1.7.10 to 1.12.2 (both 1.12.2 formats) | 22 |
| `modplatform/modrinth/updates.rs` | `ModUpdater`: `check` finds newer versions by the files' hashes, `apply` puts them in one mod at a time, each there once before and after ([mod-platforms.md](mod-platforms.md)) | 23 |
| `modplatform/curseforge/` (`api.rs`, `murmur2.rs`, `install.rs`) | CurseForge mods | 24 |
| `modplatform/curseforge/pack.rs` | CurseForge modpacks | 25 |
| `server/` (`mod.rs`, `model.rs`, `store.rs`, `properties.rs`, `eula.rs`, `process.rs`, `console.rs`) | local vanilla servers: the jobs that make and start one, files, the EULA, start and stop, the console, ports | 26 |
| `server/lan.rs`; `JoinTarget` in `launch/args.rs` | the LAN address; joining a server from the launcher | 32 |
| `server/loaders.rs`, `server/mods.rs`, `server/mods/folder.rs` | what a Fabric or Quilt server starts from; which mods may run on a server, filling a new one from an installation or a modpack; a server's own `mods/` | 27 |
| `server/forge.rs` | Forge 1.17 and newer and NeoForge servers (installer spec 1) | 28 |
| `server/forge_legacy.rs` | Forge servers 1.7.10 to 1.16.5 (spec 0 and the legacy format) | 33 |
| `server/crash.rs` | why a modded server won't start, and the mod to switch off | 34 |
| `server/players.rs`, `profiles.rs` | whitelist, operators, bans, who is online: files of a stopped server, console of a running one; name to UUID | 29 |

A brief that needs a module another brief owns may call it and add tests through it, but changes its
public API only when its own brief says so.

A brief may add the `mod` line for each module it creates to the parent module (`lib.rs`, or a
`mod.rs` another brief owns), and its own dependency lines to a crate's `Cargo.toml`, the workspace
`Cargo.toml` and `Cargo.lock`. Each new dependency still needs its row in
[engineering.md](engineering.md), so a brief that adds one owns that row.

## The app

The app never decides a Minecraft rule; it calls core and shows what core reports. `crates/app/` holds:

| File | Holds |
|---|---|
| `src/main.rs` | the start, in order: `--version`, the log, the data lock, panic reports, one Tokio runtime with two workers, settings, the other arguments, Slint's event loop. Also the second start on the CPU renderer |
| `src/screens/` | one file per screen, with no toolkit in it. `play.rs`, `installations.rs`, `mods.rs`, `settings.rs` and `accounts.rs` are state machines: an `Event` goes in, what to do comes out. `mods/find.rs` is the Mods page's other view, which finds and installs mods, `mods/updates.rs` what it knows about newer versions, and `modpacks.rs` the Installations page's, which does the same for modpacks. `servers/players.rs` and `servers/mods.rs` are the Players and Mods panels of a server's page, `servers/loader.rs` the loader in its form |
| `src/screens/accounts/sign_in.rs` | `SignInFlow`, a sign-in as the dialog sees it, and `CoreSignIn`, which runs core's |
| `src/app.rs`, `src/app/mods_page.rs`, `src/app/find_page.rs`, `src/app/modpacks_page.rs` | the Slint glue: the window, the workers behind each effect, the settings file, the picture's decoding, the notice window; the views for mods and modpacks have a file each. A future that others wait for is boxed (`App::modrinth`): each layer holds the one inside it more than once, and three layers filled the 2 MB stack of a debug build |
| `src/picker.rs` | the system's file dialog for a mod or a modpack (`Wanted`), behind the `ModPicker` trait. Tests use a stand-in: a real dialog would open on the screen of whoever runs them |
| `src/job.rs` | reads a running job: its newest progress at most 15 times a second, its warnings to the Play screen and the launcher's log, its log lines to the log alone |
| `src/messages.rs` | the app's own sentences. The words for an error kind are core's `Error::sentence()` |
| `src/panics.rs` | `logs/panic-<time>.txt` for each panic, and the path of the newest log |
| `ui/*.slint` | the drawing: `look.slint` (colours), `controls.slint`, `sidebar.slint`, `play.slint`, `installations.slint`, `modpacks.slint`, `mods.slint`, `find.slint`, `accounts.slint`, `settings.slint`, `servers.slint`, `players.slint`, `server_mods.slint`, `pages.slint` (About, and the pages to come), `main.slint` |
| `src/app/tests.rs`, `tests/start.rs` | the window drawn into memory by Slint's CPU renderer; the program itself, with no display |

- **One channel.** A click and a worker's result are both a `Message`, read by one `spawn_local` task, so the state
  changes in one place and an idle window wakes up for nothing: no timer polls. A new screen adds its events there.
- **The window is dropped while the game runs,** and a new one is filled from the state afterwards. So nothing
  that must last lives in a `.slint` property.
- **To see a screen without opening a window:** `PRISM_RUST_SHOTS=<folder> cargo test -p prism-rust` saves every
  picture the tests draw. Add `--features dev-offline` for the development build's.
- **When no GL context can be made,** the app starts itself once more with `--renderer software` and logs why. In
  Slint 1.19.1 one process can't do it: `create_renderer` reads one renderer name for every window, the context is
  made only when the event loop shows the window, and a process gets one winit event loop. On Windows Slint probes for
  OpenGL 2.0 first and takes its CPU renderer by itself.
- **Lists of any length go in a `ListView`,** which makes the rows on screen. The standard ComboBox makes them all;
  our `Picker` (`controls.slint`) takes rows with an id, a text and a quieter note, and answers with the id. A `blocked`
  row is there to be read, and its note says why; `opened` fires before the list shows, for rows that load late.
- **Give Slint a new list only when it changed** (`changed` in `app.rs`): a new model makes every row again and takes
  the keyboard away from the one that has it. The same goes for a text field while the player types in it.
- **A label beside a control says `accessible-role: none` on the `Text` itself.** Set in a component that inherits
  `Text`, it is lost, and a screen reader, and our tests, find the label in the control's place.
- **A page that can grow taller than the window sits in a `ScrollView`, with a layout around it.** Without the layout the
  scroll area doesn't learn the height, and nothing scrolls.
- **Change rows in place while their number stays** (`updated` in `mods_page.rs`): the switch that has the keyboard keeps it.

### Accounts

- **`AccountList` is read once,** on a worker, and kept in the `App`; the screens get a copy of what it holds after every
  change and every start. Play waits for it, `--autoplay` too, and always goes through `play_with_accounts`.
- **Who may play offline is `OFFLINE_POLICY` in `main.rs`:** `Always` with the `dev-offline` feature, `NeedsOwnedAccount`
  without it. With `Always`, a start that finds no `accounts.toml` makes an offline profile named `offline_name` from
  `settings.toml`. That is the setting's only use left. A profile the player removed doesn't come back.
- **A sign-in runs behind `SignInFlow`** (`start`, `cancel`), so no test reaches Microsoft or opens a browser. Each one has
  a number, and what an older one still says is ignored. A listener that can't start and a browser that doesn't open both
  lead to the code. Starting a game ends a sign-in that waits.
- **Core's sentences are shown as they stand:** the list's warnings above the rows, a launch's in the strip at the foot of
  the Play screen until the next start (three at most; the log has them all).

## Jobs

Every slow operation (install, launch, update, server start) is a job:

- The caller gets a `JobHandle { id, progress, events, cancel }`: `progress` is a `watch` with the latest snapshot
  (stage, files and bytes done and total), `events` a bounded channel (warnings, log lines, finished, failed),
  `cancel` a `CancellationToken`. Warnings and log lines go out with `try_send` and are dropped and counted when the
  channel is full; finished and failed always arrive. Whoever holds `events` drains it.
- `Stage` is one closed enum in `task.rs` (`Preparing`, `Verifying`, `Downloading`, `DownloadingGame`,
  `DownloadingJava`, `InstallingLoader(name)`, `Starting`); the app gives each one words.
- The UI reads `progress` 10 to 15 times a second; it never sees per-file events.
- Cancel leaves no partial file and no half-written state file.
- Blocking work (hashing a large file, unzipping, scanning a folder, a keyring call) runs in
  `spawn_blocking`, batched per step.

## Files the launcher writes

The data folder layout is in [engineering.md](engineering.md). The launcher's own files are TOML with
a `format_version` and are written atomically (temp file in the same folder, sync, rename, `.bak`).

```toml
# installations/<id>/installation.toml   (the game folder is installations/<id>/minecraft/)
format_version = 1
name = "Survival with friends"
memory_mb = 4096                 # absent: the default from settings.toml
[[components]]                   # ordered; Prism's uids
uid = "net.minecraft"
version = "1.21.4"
[[components]]
uid = "net.fabricmc.fabric-loader"
version = "0.16.10"
```

Component uids are Prism's: `net.minecraft`, `net.fabricmc.fabric-loader`, `org.quiltmc.quilt-loader`,
`net.minecraftforge`, `net.neoforged`. Modpack updates are left out ([overview.md](overview.md)), so a
modpack installation records nothing beyond its components. The `<id>` folder name is generated, 8 hex digits; the player's
title lives in the file, so a title with `:` or `CON` never becomes a path. Folders whose name starts with a dot are skipped.

`accounts.toml` holds `format_version`, `active` and one `[[accounts]]` for each account: `id` (8 hex digits), `kind`
(`microsoft` or `offline`), `name`, `uuid`, and for a Microsoft account `owns_game`, `checked_at` (seconds since 1970),
`client_id_hash` (the start of the SHA-256 of the build's client ID) and `secret_parts` (how many keyring entries hold a
refresh token; 0 means "sign in again", unless the keyring has one after all, whose own count wins). An entry that can't be
used, and every key nobody knows, is written back as it was.

A server is `servers/<id>/server.toml` with the server's own files beside it. The file has the installation's keys, with
`memory_mb` 2048 when absent (4096 with a loader, which is the component after `net.minecraft`), and two more: `port`, which is what `server.properties` said last (that file is what counts), and
`pending_op`, the player to make an operator at the next start, gone once the server says it is done. A server is filled in
`servers/.new/` and gets its own name when it is whole; the next `create` empties what a stopped launcher left there.
`eula.txt` alone says whether the EULA is accepted, and only `server::accept_eula` writes `eula=true`.

An installation or a server whose file, and its `.bak`, has no name or no `net.minecraft` is damaged; one with a newer
`format_version` belongs to a newer Prism Rust. Both are listed, and can be opened or deleted only. A bad `memory_mb`
is no more than a missing one. In `settings.toml` every bad key is just that key's default.

## Secrets, endpoints, User-Agent

- The Azure client ID and the CurseForge key are read at build time with `option_env!` from
  `PRISM_RUST_MSA_CLIENT_ID` and `PRISM_RUST_CURSEFORGE_API_KEY`. A build without one shows that
  feature as unavailable in plain words; nothing is ever committed, logged or printed.
- Every base URL (Mojang piston-meta, resources, libraries, the runtime index, Microsoft, Xbox, Minecraft
  services, Fabric, Quilt, the Forge and NeoForge mavens, Modrinth, CurseForge) lives in one `Endpoints`
  value with the real defaults. Tests point it at `wiremock`.
- Every request carries `User-Agent: PrismRust/<version>`, the version from `Cargo.toml`, plus
  ` (+<contact>)` when the build-time variable `PRISM_RUST_UA_CONTACT` is set (the release build sets it
  to the repository URL). Modrinth requires a User-Agent that names the launcher. `Cargo.toml` holds no
  `repository` URL or account name.

## The dev CLI

`prism-rust-cli` grows one command per brief (`versions`, `install`, `java`, `launch`, `sign-in`,
`mods`, `server` and so on). It prints plain text, exits non-zero on failure and is how builders prove a
brief against the real services. It always has `launch --offline <name>`. The app has an offline
profile only in a dev build, made with the cargo feature `dev-offline`, which `cargo xtask dist` never
enables ([decisions.md](decisions.md)).

## Checks

- `cargo xtask check`: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo test --workspace`, `cargo deny check`; clippy and the tests run again with `-p prism-rust
  --features dev-offline`, so the dev-only code stays checked. Run before every commit that ends a brief.
- `cargo xtask win --build-only --features dev-offline` builds the app for Windows as a development build.
- `cargo xtask fast`: fmt and clippy only, for commits mid-brief.
- Live tests that reach the real services carry `#[ignore]`; a brief's acceptance names the ones to
  run with `cargo test -- --ignored <name>`.
