---
summary: How Prism Rust is put together, as planned on 2026-12-21 before any code - the Cargo workspace (prism-rust-core, prism-rust-cli, prism-rust, xtask) and why the core never links a UI toolkit; the module map with the brief that creates each module; the job model (commands in, a progress watch and an event channel out, a cancel token); the installation and server files; build-time secrets, endpoints and the User-Agent; the check commands. Every brief's Files-you-OWN list comes from this page. Read before adding a module, a file format, a job or a command.
updated: 2026-12-21
---

# Architecture

Planned on 2026-12-21; no code exists yet. Crate choices and the patterns behind them are in
[engineering.md](engineering.md). Where this page and the code disagree after a brief lands, the code
wins and this page is corrected in the same commit.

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
| `paths.rs`, `settings.rs`, `error.rs`, `lock.rs` | data folder and portable mode, `settings.toml`, error kinds, the one-launcher lock | 01 |
| `platform.rs` | `Platform { os, arch }` passed as a value, never `cfg!`, so Linux tests cover Windows | 02 |
| `meta/` (`manifest.rs`, `version.rs`, `rules.rs`, `merge.rs`, `cache.rs`) | Mojang's manifest, version JSON, rules, `inheritsFrom` merge, cached metadata | 02 |
| `endpoints.rs`, `build_info.rs` | base URLs (tests point them at a mock), User-Agent, build-time secrets | 02 (endpoints), 03 (User-Agent), 12 and 21 (secrets) |
| `task.rs`, `net/` (`client.rs`, `download.rs`, `files_cache.rs`) | jobs, progress, cancel; the HTTP client and the download engine | 03 |
| `install/` (`plan.rs`, `libraries.rs`, `natives.rs`, `assets.rs`, `client_jar.rs`, `logging.rs`) | everything a version needs on disk | 04 |
| `java/` (`index.rs`, `manifest.rs`, `install.rs`) | Mojang's Java runtimes | 05 |
| `launch/` (`args.rs`, `classpath.rs`, `offline.rs`, `process.rs`, `game_log.rs`) | arguments, classpath, the offline dev profile, spawning, reading the game's output | 06 |
| `launch/crash.rs` | crash detection and the plain-words reason | 11 |
| `installation/` (`model.rs`, `store.rs`) | installations and their components | 10 |
| `auth/` (`msa.rs`, `xbox.rs`, `minecraft.rs`, `accounts.rs`, `secret_store.rs`) | the sign-in chain, the account list, the keyring | 12 |
| `loader/` (`fabric_like.rs`) | Fabric and Quilt | 14 |
| `loader/forge/` (`installer.rs`, `processors.rs`) and `loader/forge/legacy.rs` | Forge and NeoForge, then Forge 1.7.10 to 1.12.2 | 18, 19 |
| `mods/` (`jar_meta.rs`, `folder.rs`, `index.rs`) | reading mod jars, enabling and disabling, per-mod metadata | 15 |
| `modplatform/modrinth/` (`api.rs`, `install.rs`, `updates.rs`, `mrpack.rs`) | Modrinth mods, updates, modpacks | 16, 17, 20 |
| `modplatform/curseforge/` (`api.rs`, `murmur2.rs`, `install.rs`, `pack.rs`) | CurseForge mods and modpacks | 21, 22 |
| `server/` (`model.rs`, `store.rs`, `properties.rs`, `eula.rs`, `process.rs`, `console.rs`) | local servers | 23 |
| `server/loaders.rs`, `server/mods.rs` | modded servers | 24 |
| `server/lan.rs` | the address friends on the network use | 25 |
| `server/players.rs`, `profiles.rs` | whitelist, operators, bans; name to UUID | 26 |

A brief that needs a module another brief owns may call it and add tests through it, but changes its
public API only when its own brief says so.

## The app

`crates/app/src/` holds `main.rs` (one Tokio runtime with two worker threads, then the toolkit's event
loop), `messages.rs` (every sentence a player reads, in one place), one file per screen under
`screens/` (play, installations, mods, servers, accounts, settings, about) and the toolkit glue that
brief 08 picks. The app never decides a Minecraft rule; it calls core and shows what core reports.

## Jobs

Every slow operation (install, launch, update, server start) is a job:

- The caller gets a `JobHandle { id, progress, events, cancel }`: `progress` is a `watch` with the latest
  snapshot (stage, files and bytes done and total), `events` a bounded channel of things that must
  arrive (warnings, log lines, finished, failed), `cancel` a `CancellationToken`.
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
`net.minecraftforge`, `net.neoforged`. A modpack installation adds a `[pack]` table (source, project
id, version id) so it can be updated. Servers use the same shape in `servers/<id>/server.toml`, with
the server's files beside it. The `<id>` folder name is generated; the player's title lives in the
file, so a title with `:` or `CON` never becomes a path.

## Secrets, endpoints, User-Agent

- The Azure client ID and the CurseForge key are read at build time with `option_env!` from
  `PRISM_RUST_MSA_CLIENT_ID` and `PRISM_RUST_CURSEFORGE_API_KEY`. A build without one shows that
  feature as unavailable in plain words; nothing is ever committed, logged or printed.
- Every base URL (Mojang piston-meta, resources, libraries, the runtime index, Microsoft, Xbox, Minecraft
  services, Fabric, Quilt, the Forge and NeoForge mavens, Modrinth, CurseForge) lives in one `Endpoints`
  value with the real defaults. Tests point it at `wiremock`.
- Every request carries `User-Agent: PrismRust/<version> (+<repository URL>)`, both taken from
  `Cargo.toml`, which Modrinth requires.

## The dev CLI

`prism-rust-cli` grows one command per brief (`versions`, `install`, `java`, `launch`, `sign-in`,
`mods`, `server` and so on). It prints plain text, exits non-zero on failure and is how builders prove a
brief against the real services. The offline dev profile exists only here, behind
`launch --offline <name>`, until sign-in lands ([decisions.md](decisions.md)).

## Checks

- `cargo xtask check`: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo test --workspace`, `cargo deny check`. Run before every commit that ends a brief.
- `cargo xtask fast`: fmt and clippy only, for commits mid-brief.
- Live tests that reach the real services carry `#[ignore]`; a brief's acceptance names the ones to
  run with `cargo test -- --ignored <name>`.
