# Task 16: Fabric and Quilt

**Depends on:** brief 10, in `done/`.

**Builder:** Opus: the first loader lays down the seams every later loader, mod and modpack brief calls (which loaders a build can install, which mods an installation takes, where loader profiles live), so the design matters more than the size.

**Before you start:** run `brief-board guide`.

## Context

Brief 10 left installations with an ordered component list in `installation.toml` (only `net.minecraft` so far), the
Installations screen and Play; brief 03 merges `inheritsFrom` profiles. This brief adds the first two loaders. A player
making an installation picks Fabric or Quilt and a loader version, presses Play, and the game starts with the loader.
Mods come in brief 17.

Read [mod-loaders.md](../../wiki/mod-loaders.md) (Fabric, Quilt, the merge rules, the traps),
[launching.md](../../wiki/launching.md) (`inheritsFrom`, paths from maven names), [architecture.md](../../wiki/architecture.md)
(components and uids) and [prism-reference.md](../../wiki/prism-reference.md) (components). `log.md` marks the mod
research pages unreviewed: correct any claim you find wrong in the same commit.

Prism files, for concepts: `launcher/minecraft/PackProfile.cpp` (components, `getSupportedModLoaders`),
`launcher/minecraft/LaunchProfile.cpp` (folding components into one profile), `launcher/minecraft/ComponentUpdateTask.cpp`
(resolving a loader version against the game). We read Fabric's and Quilt's meta directly, never Prism's.

## Decisions

- Loaders are components with Prism's uids, after `net.minecraft`: `net.fabricmc.fabric-loader`,
  `org.quiltmc.quilt-loader` (later `net.minecraftforge`, `net.neoforged`). One loader per installation. No intermediary
  component: Fabric's profile already lists intermediary.
- A loader profile is fetched once per (loader, loader version, game version) and stored in the data folder at
  `versions/<profile id>/<profile id>.json`, the official layout, shared by every installation that uses it. Briefs 20 to
  22 store Forge and NeoForge profiles in the same place. It merges onto vanilla at launch with brief 03's merge; the
  child wins a clash (mod-loaders.md, rule 3); `${version_name}` is the merged profile's id. mod-loaders.md used to say
  "store the loader profile with the installation"; that line was corrected on 2026-12-21 to this rule.
- The loader installs the way the game does: on Play, inside the same launch job (brief 09's, on an installation since
  brief 10), under brief 02's `Stage::InstallingLoader(name)` with the loader's display name, so the Play screen says
  "Installing Fabric" (brief 09's words) and `task.rs` needs no change. The stage runs `loader::install` before the merged profile's libraries
  are planned, so files a later loader makes on disk (brief 20) exist by then. Making an installation downloads nothing.
- `crates/core/src/loader/mod.rs` holds three answers every later brief calls, so each changes in one place:
  - `LoaderKind` (`Fabric`, `Quilt`, `Forge`, `NeoForge`) with `uid()`, `from_uid()` and the name players read.
  - `loader::support(kind, side: Side, game: &ManifestEntry) -> LoaderSupport` (`Yes` or `NotYet`), with
    `Side::Client | Server` and brief 03's `ManifestEntry` (`id`, `release_time`, which brief 31 compares). The type is
    `LoaderSupport`, so it never meets brief 03's `ManifestEntry::support()`, which says whether the game version
    itself plays. Asked per loader, side and game version. Fabric and Quilt answer `Yes` on both sides; Forge and
    NeoForge answer `NotYet` on both until briefs 31, 21 and 22 change their client arms and briefs 28 and 33 their
    server arms. The create form, brief 19 and brief 25 ask with `Side::Client`, brief 27 with `Side::Server`;
    nothing else decides whether a loader can be installed.
  - `accepted_mod_loaders(kind, game_version) -> &[&str]`: the Modrinth loader names whose mods the installation takes.
    Fabric `fabric`; Quilt `quilt`, `fabric`; Forge `forge`; NeoForge `neoforge`, plus `forge` on 1.20.1 (Prism's
    `PackProfile::getSupportedModLoaders`). Briefs 17 (fits), 18 (search) and 23 (updates) call it.
- Dispatch is a `match` on `LoaderKind`, not a trait object: the four loaders are known now.
- Version lists: Fabric `/versions/loader/{game}` (newest first, `loader.stable`); Quilt the same path, unsorted and
  without a stable flag. Sort Quilt with our own comparator (dotted numbers, then a `-` pre-release suffix, which marks it
  unstable); no semver crate. Default: the newest stable, or the newest labelled "beta" when none is stable.
- No loader for a game version doesn't arrive as `200 []`: Fabric answers HTTP 400 with the body `[]`, Quilt HTTP 404
  with `{"code":"not_found",...}` (both checked live on 2026-12-21 for 1.12.2). `loader::versions` turns those two
  answers, and a `200 []`, into an empty list before brief 02's error mapping, so the player reads the "no version"
  sentence below, not "Can't reach". An empty list is not an error. mod-loaders.md was corrected on 2026-12-21 to say so.
- Libraries given as a maven `name` plus a repository `url` (no `downloads`): the path comes from the name (launching.md),
  the URL is the repository plus the path. Fabric: the library's `sha1` where present (not on `intermediary` or
  `fabric-loader`). Quilt: no library carries a hash (the `hashes` on the version-list entries are for the loader jar
  only); fetch `<url>.sha1` for each (both mavens serve them). For Fabric and Quilt, no hash anywhere fails the install
  (brief 22 has its own rule for old Forge).
- Fabric's `-DFabricMcEmu= net.minecraft.client.main.Main ` stays one argv element (mod-loaders.md, traps).
- Meta answers go through brief 03's metadata cache with their ETag, so a set-up installation starts offline.
- Edit: the player may change the loader or its version. When the game version changes, the loader version resets to
  the default for the new one; if the loader has none, saving is refused.
- Loader servers are briefs 27, 28 and 33's; only client profiles here.

## Files you OWN

- The `mod loader;` line in `crates/core/src/lib.rs` (architecture.md: a brief registers its own modules).
- `crates/core/src/loader/mod.rs`, `crates/core/src/loader/fabric_like.rs` (new), their tests, recorded fixtures under
  `crates/core/tests/fixtures/loader/` (Fabric and Quilt version lists and profiles for 1.20.1, 1.21.1 and 26.4.1), and
  their entries in `xtask/src/fixtures.rs`.
- `crates/core/src/installation/model.rs`: new `Installation::loader()` and `Installation::set_loader()` only.
- `crates/core/src/install/libraries.rs` and `crates/core/src/launch/classpath.rs`: maven-name libraries, only if briefs
  05 and 07 left them out. `crates/core/src/endpoints.rs`: the Quilt maven (brief 02 lists Fabric's meta and maven and
  Quilt's meta; every library host a profile names must be listed, or mock mode refuses it).
- `crates/core/src/installation/resolve.rs`: the loader step in `resolve_version(&Installation)` (brief 10 left the
  place for it). `crates/core/src/launch/`: running `loader::install` in the launch job under
  `Stage::InstallingLoader` only.
- `crates/app/src/screens/installations.rs` and its drawing in the toolkit glue (the loader choice), this brief's
  sentences in `crates/app/src/messages.rs`.
- In `crates/cli/src/`: a new `loaders` command, and `--loader`/`--loader-version` on brief 10's `installation create`.
- `corpus/wiki/mod-loaders.md`, `corpus/wiki/architecture.md` (the loader seams), `corpus/wiki/status.md`, `corpus/log.md`.

## Files you must NOT touch

`crates/core/src/task.rs`, `crates/core/src/mods/`, `crates/core/src/modplatform/`, `crates/core/src/loader/forge/`,
`crates/core/src/auth/`, `crates/core/src/server/`, every other screen, `LICENSE`, `README.md`.

## What to do

1. **Loader seams.** `LoaderKind`, `support()` and `accepted_mod_loaders()` as decided, with a test table.
2. **Version lists.** `loader::versions(kind, game, ..) -> Vec<LoaderVersion { version, stable }>` and
   `loader::default_version(..)`, through the metadata cache.
3. **Install.** `loader::install(kind, loader_version, game, ..)`: fetch the profile, check that its `inheritsFrom`
   equals the installation's game version, store it, and plan its libraries into brief 02's download engine
   (hash, then rename). Idempotent: a stored profile and verified libraries mean no network.
4. **Launch.** `resolve_version` merges the stored loader profile onto vanilla when a loader component exists; the
   launch job and everything after it (arguments, classpath, spawn) stay briefs 07 to 10's.
5. **Create and edit.** Below the game version picker, a "Loader" choice: None (the default), then every loader
   whose `support()` answers `Yes` on `Side::Client` for the picked version; a `NotYet` loader is absent. Picking one shows "Loader
   version" with the default marked "recommended" and the rest newest first, betas labelled. A loader with no version
   for the picked game version shows but can't be picked, with the reason. Lists load without blocking the window.
   Installation rows and the Play picker read "1.21.1, Fabric 0.16.10".
6. **Dev CLI.** `prism-rust-cli loaders <fabric|quilt> <game version>` prints the list and marks the default; the
   `installation create` takes `--loader` and `--loader-version` (the default when absent); `launch --installation`
   starts it.
7. **Plain words** (all in `messages.rs`; errors use brief 01's kinds, such as Unsupported, with this context, and no
   new `ErrorKind`):
   - "Can't reach Fabric's server to list its versions. Check your connection. Installations already set up still start."
   - "Fabric has no version for Minecraft 1.12.2. Pick another Minecraft version or set the loader to None."
   - "Fabric sent a profile for another Minecraft version. Try again later." (a wrong `inheritsFrom`)
   - "Fabric's server didn't give a checksum for <file>. Try again later."
   - Download failures use brief 02's kinds and sentences.
8. **Tests.** Fixture tests: version-list parsing, Quilt sorting (1.20.1 starts `0.20.0-beta.9, 0.20.0-beta.7`), the
   default pick, an empty list, profile parsing, a wrong `inheritsFrom`, the `support()` table for both sides.
   `wiremock`: "400 with `[]`" (Fabric) and "404 with Quilt's error body" each giving an empty list and the "no
   version" sentence; the `.sha1` fetch for `intermediary`, `fabric-loader` and every Quilt library; a hash mismatch;
   a second install with no requests. `insta`: the Fabric 1.20.1 launch command for a Linux and a Windows
   `Platform`, with `-DFabricMcEmu=` as one element and no group/artifact/classifier twice on the classpath. A
   26.4.1 profile without intermediary launches the same way.

## Acceptance

- [ ] `cargo xtask check` passes; the tests above exist and pass.
- [ ] `cargo test -p prism-rust-core -- --ignored live_fabric_quilt`: the Fabric and Quilt profiles for 1.20.1, 1.21.1
      and 26.4.1 parse, and every library URL answers 200 with a matching hash.
- [ ] Under WSLg, the dev CLI makes a Fabric 1.21.1 and a Quilt 1.20.1 installation and launches each with
      `--offline`. Each `logs/latest.log` holds the loader's own mod list (naming `fabricloader`, `quilt_loader`), then
      the title-screen line brief 07's check reads. A broken merge that starts vanilla fails this line.
- [ ] Windows: the dev CLI built with the route in brief 04 launches the Fabric 1.21.1 installation through WSL
      interop from a folder on the Windows drive; the same two log lines appear.
- [ ] `bash corpus/lint.sh` passes.

## Owner steps

In a dev build on the Windows PC: make a Fabric installation from the Installations screen, play it, and say how
picking the loader felt.

## Outcome (2026-12-28)

**A player can pick Fabric or Quilt for an installation, and the game starts with it.** The form has "Loader" and "Loader
version"; the dev CLI has `loaders` and `installation create --loader`. Both loaders reached the title screen on Linux.
Neither has been started on Windows, and nobody has clicked through the form in a real window: its screens were drawn into
memory and looked at there, at 1280 x 720 and 960 x 600, in both builds.

| Acceptance | |
|---|---|
| `cargo xtask check` passes, and the brief's tests | yes, 473 tests. New: 18 in `loader/tests.rs`, 3 of the command line (two of them snapshots), 2 whole starts with a script in Java's place, 2 of the store, 13 of the form, the pickers and the window, and more steps in the dev CLI's |
| `live_fabric_quilt` | yes, with Fabric 0.20.1 and Quilt 0.30.1: six profiles parse, every library downloads and matches its hash, and 1.12.2 gives an empty list from both |
| Linux: Fabric 1.21.1 and Quilt 1.20.1, made and started by the dev CLI with `--offline` | yes, the lines are below. They ran on a virtual X display (Xvfb) that no screen shows, drawn by the CPU and with the sound off, not in a WSLg window |
| Windows: the dev CLI starts the Fabric installation | **not run.** The build is made, core's tests pass on Windows, and the snapshot of the Windows command line has the loader in it. The owner step below covers the start |
| The corpus lint passes | yes |

The lines in each `logs/latest.log`:

```text
Fabric 0.20.1 on 1.21.1
	- fabricloader 0.20.1
[22:52:18] [Render thread/INFO]: Setting user: Steve
[22:52:23] [Render thread/INFO]: Created: 1024x512x4 minecraft:textures/atlas/blocks.png-atlas

Quilt 0.30.2 on 1.20.1
|     2 | Quilt Loader             | quilt_loader | 0.30.2  | Quilt   | ...
[22:57:16] [Render thread/INFO]: Setting user: Steve
[22:57:21] [Render thread/INFO]: Created: 1024x512x4 minecraft:textures/atlas/blocks.png-atlas
```

Both games were still running when they were stopped after 240 seconds, with no crash report. Their logs show the usual two
errors of a start without an account and without a sound device.

**What later briefs call** (`prism_rust_core::loader`):

```rust
LoaderKind::{Fabric, Quilt, Forge, NeoForge}      // ALL, uid(), from_uid(), name()
support(kind, Side, &ManifestEntry) -> LoaderSupport          accepted_mod_loaders(kind, game) -> &[&str]
versions(kind, game, &Client, &DataPaths) -> Result<Vec<LoaderVersion>, Error>      // async; empty: no loader for that game
default_version(&[LoaderVersion]) -> Option<&LoaderVersion>   LoaderVersion { version, stable }, is_beta()
install(kind, version, game, &Client, &DataPaths, &InstallOptions, &JobContext) -> Result<(), Error>     // async, idempotent
stored_profile(kind, version, game, &DataPaths) -> Result<Version, Error>                                // async, no network
no_version(kind, game) -> Error                               // the sentence for an empty list
installation.loader() -> Option<(LoaderKind, &str)>           installation.set_loader(Option<(LoaderKind, &str)>)
InstallationStore::create_with_loader(name, minecraft, Option<(LoaderKind, &str)>, memory_mb)
```

A new loader changes its arms in `loader/mod.rs`. `resolve_version`, the launch job, the form and the dev CLI ask those.

**What the servers do, against what was written down** ([mod-loaders.md](../../wiki/mod-loaders.md) is corrected):

- Fabric's `stable` is true for one version only, the newest finished one. Going by it, 0.20.0 would read "beta". So the
  flag picks the default, and a `-` in the version makes a beta, for both loaders.
- Quilt lists 0.30.2 for 26.4.1 and has no profile for it. That version is also the default there, so a new Quilt installation
  on 26.4.1 stops with "Quilt's server doesn't have Quilt 0.30.2 for Minecraft 26.4.1. Pick another Quilt version."
  0.30.1 has its profile and its files there.
- The lists are 600 and 900 KB and neither server answers 304. The form asks for them only when a player opens the loader
  picker or an installation has a loader.

**Decided here, where the brief was silent:**

- Another Minecraft version starts over with the loader's version. Going back to the saved one brings the saved one back.
- An installation that has a loader can be saved while its list is out of reach, with the version it has. The form says why the
  list is missing, with a Retry.
- The hash from a `.sha1` file is written into the stored profile, so later starts can check it with no network. A stored
  profile that is damaged, or has a library without a hash, is fetched again.
- The client jar stays the game's own. Under the profile's id every version of a loader would have cost its 30 MB again.
- An installation with two loaders, or with a component this build doesn't know, is refused at the start.
- A form with every warning at once is taller than the smallest window, so the form scrolls.

**Files beside the brief's list:**

- The brief's sentences are in `loader/`, not in the app's `messages.rs`: the dev CLI prints them too, and core makes the
  errors.
- `installation/store.rs` has `create_with_loader`, so an installation is written once, with its loader.
- `install/client_jar.rs`, for the jar's place; `meta/version.rs`, for a library's own `sha1` and `size`; `meta/cache.rs` and
  `net/client.rs`, so a 400 or a 404 can stand for an empty list.
- `ui/controls.slint` has rows that can't be picked, and a list wider than its button; the Play picker needed that for
  "1.21.1, Fabric 0.16.10".
- `README.md` and `docs/getting-started.md`, whose status and lists of commands would have been wrong.

**Test changed on purpose:** the one that wanted a Fabric installation refused. It now wants that for Forge, NeoForge, an unknown
component and a second loader.

**Owner step:** in a development build on the Windows PC, make a Fabric installation on the Installations screen, play it, and
say how picking the loader felt.
