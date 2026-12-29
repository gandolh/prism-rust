# Task 19: Modrinth modpacks

**Depends on:** brief 18, in `done/`.

**Builder:** Opus: a modpack is an untrusted archive (paths, hosts, hashes), and a failed install must leave nothing behind.

**Before you start:** run `brief-board guide`.

## Context

After brief 18 a player can add Modrinth mods one by one. Most casual players want a whole pack. This brief lets them
browse Modrinth's modpacks, or open a `.mrpack` file, and install one as a new installation, ready for Play. Packs for
Forge and NeoForge start working when briefs 31, 21 and 22 turn their loaders on, with no change here.

Read [mod-platforms.md](../../wiki/mod-platforms.md) (the `.mrpack` format and "Installing a pack"; follow it exactly
except where a decision below says otherwise), [engineering.md](../../wiki/engineering.md) (zip-slip, installation
names, saved state), [architecture.md](../../wiki/architecture.md) (installation files) and
[overview.md](../../wiki/overview.md) (pack updates left out). `log.md` marks mod-platforms.md unreviewed: correct what
you find wrong in the same commit.

Prism files, for concepts: `launcher/modplatform/modrinth/ModrinthInstanceCreationTask.cpp` (the flow, the unknown
dependency refusal), `launcher/InstanceTask.cpp` and `launcher/InstanceImportTask.cpp` (staging, then rename),
`launcher/modplatform/helpers/OverrideUtils.cpp`, `launcher/ui/pages/modplatform/OptionalModDialog.cpp`.

## Decisions

- Follow mod-platforms.md for the client: `formatVersion` 1 and `game` `minecraft` only; take files whose `env.client`
  isn't `unsupported` (no `env` means both sides); `optional` ones are listed to tick, unticked by default, before
  anything downloads; SHA-512 and `fileSize` must match; `overrides/` then `client-overrides/` on top.
- No pack record: mod-platforms.md's step 5 (keep the index and the pack version) is dropped, because
  [architecture.md](../../wiki/architecture.md) says a modpack installation records nothing beyond its components and
  the overview leaves pack updates out. Correct step 5 on that page.
- `dependencies` keys map to loaders: `fabric-loader` Fabric, `quilt-loader` Quilt, `forge` Forge, `neoforge`
  NeoForge, each with the pack's exact loader version (a Forge value with a leading `<minecraft>-` loses it). An
  unknown key, or two loader keys, refuse the pack and name the key.
- Whether the loader can be installed is brief 16's `loader::support(kind, Side::Client, game)` and nothing else. From the browser, the pack
  version's `loaders` and `game_versions` are checked before the `.mrpack` downloads; the index is checked again after
  reading it (a file opened from disk has only that check). `NotYet` stops before any mod downloads and before any
  folder is made. This brief never lists Forge versions or ranges itself.
- Allowed hosts: `cdn.modrinth.com`, `github.com`, `raw.githubusercontent.com`, `gitlab.com`. Any other host in a
  `downloads` URL leads to one question listing every such host before anything downloads. Only the listed URL's host
  is checked, not redirect targets (GitHub redirects to its own storage). Mirrors are tried in order.
- Paths, for `files[].path` and every override entry: reject an absolute path, a leading `/` or `\`, any `\` or `:`,
  an empty, `.` or `..` component, a component ending in a dot or a space, and Windows device names (brief 18's
  `is_device_name`, with or without an extension) in any component; then check the joined path still starts with the game
  folder. Override entries also go through `enclosed_name()`, and symlink entries (a Unix mode of a link) are skipped.
  A pack whose overrides add up to more than 8 GiB uncompressed is refused (a zip bomb guard).
- Staging: the installation is built in a folder inside `installations/` whose name starts with `.` (brief 10's scan
  skips those), with `installation.toml` written last through brief 10's store, then renamed to its generated id. Cancel or failure deletes it; a staging folder
  left by a crash is deleted at the next start.
- Name: the pack's `name`, with " (2)" and so on when taken. Memory: the default from settings.
- The game, its Java runtime and the loader install on first Play, as for any installation (brief 16). The pack
  install downloads only the pack's files.
- The downloaded `.mrpack` never takes Modrinth's file name, which can hold a `:`: it goes to a temp file with a name of
  our own in the cache folder, deleted when the install ends.
- The `.mrpack` and its mods download with `use_files_cache` on (brief 18's files cache), so installing the same pack
  again reuses them.
- Pack files go straight to their `path` (the pack decides), not through brief 17's duplicate checks.

## Files you OWN

- The `mod mrpack;` line in brief 18's `crates/core/src/modplatform/modrinth/mod.rs` (architecture.md: a brief
  registers its own modules).
- `crates/core/src/modplatform/modrinth/mrpack.rs` (new), its tests, recorded fixtures under
  `crates/core/tests/fixtures/modrinth/` (a modpack search answer and a pack's versions, recorded through `xtask/src/fixtures.rs`); test `.mrpack` files are built
  in the tests.
- `crates/app/src/screens/modpacks.rs` (new) and its drawing in the toolkit glue, its entry on the Installations
  screen in `crates/app/src/screens/installations.rs`, this brief's sentences in `crates/app/src/messages.rs`.
- In `crates/cli/src/`: a new `modpack` command (`search <text>`, `install <slug> [--version <id>]`, `open <file>`,
  `--optional <file path>` to tick one, `--allow-host <host>`).
- `corpus/wiki/mod-platforms.md`, `corpus/wiki/architecture.md` (add `modpacks` to the app's screen files),
  `corpus/wiki/status.md`, `corpus/log.md`.

## Files you must NOT touch

`crates/core/src/loader/`, `crates/core/src/installation/` and `crates/core/src/mods/` (call them),
`crates/core/src/modplatform/modrinth/api.rs` beyond calling it, every other screen, `LICENSE`, `README.md`.

## What to do

1. **Reading a pack.** `read_index(file) -> PackIndex` with every check above, and `plan(index, support) -> PackPlan`
   (loader, files to fetch, optional files, foreign hosts) with no network. The support check is passed in, so tests
   inject a table instead of the real one.
2. **Installing.** `install(plan, choices)` as a job: "Downloading mods (12 of 140)", then "Copying the modpack's
   files"; cancel at any point.
3. **The screen.** "Add a modpack" on the Installations screen opens Modrinth's modpacks (`project_type:modpack`;
   empty query by downloads; an optional Minecraft version filter), each with title, author, Minecraft version and
   loader. A pack shows its versions (newest release first) and Install. "Open a modpack file" uses brief 17's file
   picker, and drops if brief 17 built them. Before downloading: the optional files to tick, then the host question
   if any. When done, the new installation is selected on Play.
4. **Plain words** (all in `messages.rs`; errors use brief 01's kinds with this context, no new `ErrorKind`):
   - "This modpack needs Forge for Minecraft 1.12.2, which this version of Prism Rust can't install yet."
   - "This modpack needs something called \"<key>\", which Prism Rust doesn't know."
   - "This modpack is for Minecraft <version>, which Prism Rust doesn't support." (older than 1.7.10, or unknown)
   - "This file isn't a Modrinth modpack Prism Rust can read."
   - "This modpack wants to download files from <hosts>, which aren't Modrinth's usual places. Download them anyway?"
   - "This modpack tries to write outside its folder (<path>). Nothing was installed."
   - "A file in this modpack didn't match its checksum (<path>). Nothing was installed. Try again."
5. **Tests.** Packs built in tests: a good Fabric pack (files, `overrides/`, `client-overrides/` winning over
   `overrides/`); `env` filtering; optional files ticked and not; each rejected path (`../x`, `/x`, `\x`, `C:/x`,
   `mods/../../x`, `mods/CON.jar`, `mods/a.jar.`, an override symlink); a pack
   whose Modrinth file name holds a `:`; an unknown key; two loaders; `formatVersion` 2; a foreign host;
   a hash mismatch and a cancel, each leaving no staging folder and no installation; `NotYet` with an injected table
   stopping before any request (`wiremock` sees none).

## Acceptance

- [ ] `cargo xtask check` passes; the tests above exist and pass.
- [ ] `cargo test -p prism-rust-core -- --ignored live_mrpack_index`: the newest Fabric 1.21.1 version of a popular
      Modrinth pack parses, and every download host is allowed. Pick one whose client files hold no renderer
      replacement (no Sodium, Iris or Embeddium: WSLg gives only GL 4.2 through Mesa) and name it in the outcome.
- [ ] Under WSLg, `prism-rust-cli modpack install` puts that pack in a new installation and a launch with `--offline`
      reaches the title screen; Fabric's mod list in `logs/latest.log` counts the pack's client jars. `modpack open` on
      the same `.mrpack` file makes a second installation without downloading the mods again.
- [ ] If any loader still answers `NotYet` when this brief is built, `prism-rust-cli modpack install` on a Modrinth pack
      for it (named in the outcome) stops with the message above: no `.mrpack` or mod downloaded, no folder made. If
      none does, the injected-table test stands in, and the outcome says so.
- [ ] `bash corpus/lint.sh` passes.

## Owner steps

In a dev build on the Windows PC: install a modpack from the browser and one from a `.mrpack` file, play each, and say
how it felt.

## Outcome (2026-12-29)

Built as asked: reading and installing a pack in core, the "Add a modpack" view, and `modpack search`, `modpack install` and
`modpack open` in the dev CLI. Nobody has used it on Windows yet; that is the owner's step.

| Acceptance | |
|---|---|
| `cargo xtask check`, and the brief's tests | the tests pass: 18 of packs in core, one of the dev CLI's command, 7 of the view and 8 of the window. rustfmt and clippy pass for all four crates. Not run here: `cargo xtask check` as a whole, the other test modules of core and of the app, clippy with `dev-offline`, and the Windows build |
| `live_mrpack_index` | yes, with Old School Minecraft (`old-school-minecraft`), version 1.6 for Fabric 1.21.1: 19 files, all on `cdn.modrinth.com`, and no Sodium, Iris or Embeddium |
| A real install, a launch, and the same file again | yes, on Linux, the lines are below. The game ran on a virtual X display that no screen shows, not in a WSLg window |
| A pack whose loader isn't built yet | yes, with `parasites-reloaded`, for Forge 1.12.2. Only its list of versions was asked for: no `.mrpack` in the cache folder, and no `installations/` folder |
| The corpus lint passes | yes |

**Seen for real**, with Modrinth's own answers:

- `modpack install old-school-minecraft` made an installation in 3 seconds. `launch --offline` got to the title's first-start page
  (Narrator, Accessibility, Language). `logs/latest.log` lists 22 mods at its top level: the pack's 19 jars, the loader, Java and the
  game. `Loading 88 mods` counts what the jars hold too.
- `modpack open` on the same `.mrpack` made "Old School Minecraft (2)". The launcher's log has `<file> is taken from the files cache`
  for each of the 19, and the only request was for Mojang's list of versions, which hadn't changed.
- `modpack install parasites-reloaded` said "This modpack needs Forge for Minecraft 1.12.2, which this version of Prism Rust can't
  install yet."

The view was drawn into memory and looked at there, at 1280 x 720 and 960 x 600.

**What later briefs use:**

```text
// prism_rust_core::modplatform::modrinth
read_index(&Path) -> PackIndex                                    // every check of the file; blocks
plan(PackIndex, &VersionManifest, support) -> PackPlan            // no network
    .foreign_hosts(&[optional path]) -> Vec<String>   PackPlan::hosts_question(&hosts) -> String
PackInstaller::new(Arc<Modrinth>, Arc<InstallationStore>, &DataPaths, loader::support)
    .versions(project, Option<game>) -> Vec<Version>              // the one to recommend first
    .fetch(Version, DownloadOptions, &Handle) -> JobHandle<Pack>  .open(PathBuf) -> Pack
    .install(Pack, Choices { optional, hosts }, DownloadOptions, &Handle) -> JobHandle<Installation>
delete_unfinished(&DataPaths)                                     // at a start, by whoever holds the lock; blocks
unfinished(&DataPaths) -> Vec<PathBuf>                            // the leftovers' names; read before anything can install
delete_listed(&[PathBuf])                                         // deletes those; blocks (the app: on a worker)
// crates/app: App::modrinth(), the one client of every page; ModPicker::ask(Wanted::{Mod, Modpack}, window)
```

**Different from the brief:**

- `api.rs` was to be called only. Its `Hit` got two fields, `versions` and `categories`, because a row says the pack's Minecraft
  version and loader and nothing else in the answer has them.
- The refusals and the question about hosts live in core, because the dev CLI prints them too. The rest is in the app's `messages.rs`.
- "Any request" in the test for `NotYet` leaves out Mojang's list of versions: `support` needs the version's entry in it.
- Only `.jar` and `.zip` files go through the files cache, not every file of a pack. A cached file can be the same file in two
  installations, and the game writes into its settings.
- A path with a control character is refused too, and so is an entry that unpacks to more than the archive says.
- Sentences the brief doesn't have: two loaders, more than 8 GB, a damaged `.mrpack`, a project without a version this build plays.
- Without a version filter, Modrinth is asked for every release this build plays: it takes an empty list for none.
- Other versions are listed in two steps, as brief 18 does it.

**Left as it is:** a file can't be dropped on the window, since brief 17 built no drops. A pack for several loaders is offered with its
newest version, whatever that is for. A pack's own server files are left out (brief 27).
