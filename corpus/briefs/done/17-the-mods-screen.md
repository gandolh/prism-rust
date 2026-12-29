# Task 17: The Mods screen

**Depends on:** brief 16, in `done/`.

**Builder:** Sonnet: narrow work on formats [mod-files.md](../../wiki/mod-files.md) already lays out, on the screen patterns briefs 09 and 10 set.

**Before you start:** run `brief-board guide`.

## Context

After brief 16 an installation can carry Fabric or Quilt, but the player can't see or manage its mods. This brief adds
the sidebar's Mods screen for the selected installation: every jar in its game folder's `mods/` with name, version and
whether it fits the installation's loader; a switch to turn each on and off; remove; add from a file. Mods from
Modrinth come in brief 18, updates in brief 23.

Read [mod-files.md](../../wiki/mod-files.md) (the five metadata files, `.disabled`, the traps),
[glossary.md](../../wiki/glossary.md) (mod, game folder), [engineering.md](../../wiki/engineering.md) (blocking work,
file locks, errors) and [architecture.md](../../wiki/architecture.md) (jobs). `log.md` marks mod-files.md unreviewed:
correct what you find wrong in the same commit.

Prism files, for concepts: `launcher/minecraft/mod/tasks/LocalModParseTask.cpp` (which entries it reads and how
leniently), `launcher/minecraft/mod/Resource.cpp` (the `.disabled` suffix), `launcher/minecraft/mod/ModFolderModel.cpp`.

## Decisions

- No per-mod metadata files: no `.index` folder, no `.pw.toml` ([overview.md](../../wiki/overview.md) leaves them out;
  brief 23 finds updates by hash). mod-files.md's "write the same files" recommendation is superseded: rewrite that
  paragraph to say so.
- Read only the zip's central directory and the metadata entries (`fabric.mod.json`, `quilt.mod.json`,
  `META-INF/mods.toml`, `META-INF/neoforge.mods.toml`, `mcmod.info`); never extract a jar. A jar holding several is
  shown once, from the entry of the installation's loader if present, else the first in that order.
- What a jar is made for, as Modrinth loader names: `fabric.mod.json` fabric; `quilt.mod.json` quilt;
  `neoforge.mods.toml` neoforge; `mods.toml` forge, or neoforge when its dependencies name `neoforge` (NeoForge up to
  20.4 used `mods.toml`); `mcmod.info` forge. It fits when one of those is in brief 16's
  `accepted_mod_loaders()` for the installation. A jar with no metadata shows its file name and "can't tell".
- Lenient parsing: serde with defaults, never `deny_unknown_fields`. `mcmod.info` is often hand-written: try strict
  JSON, then once more after removing trailing commas and escaping raw newlines inside strings, then fall back to the
  file name. No JSON5 or lenient-JSON crate.
- `version = "${file.jarVersion}"` reads `Implementation-Version` from `META-INF/MANIFEST.MF` with a small reader
  (`Key: value` lines; a line starting with one space continues the one before, since lines wrap at 72 bytes). Any
  other unexpanded `${...}` shows "unknown version".
- Reading runs off the UI thread: the file list split into chunks of 16, one `spawn_blocking` per chunk in a
  `JoinSet`. Results are cached in memory per (file name, size, mtime) for the session. No rayon.
- The folder is read when the screen opens, after each change and on "Refresh". No folder watcher: no background work
  when idle.
- Switching: append `.disabled`, or strip exactly the last `.disabled`. If the target name already exists, refuse and
  name both files (mod-files.md). Renames and deletes use brief 01's `rename_retry` and `remove_retry` (5 tries, 100 ms to 2 s) for antivirus and
  sharing locks.
- Remove asks once, then deletes the file. No recycle bin: it needs another crate.
- Add from a file copies (never moves) the jar into `mods/` through a temp file in `mods/` and a rename. Only `.jar` is
  accepted. If an enabled jar holds the same mod id, or the file name exists, ask to replace; the old file goes only
  after the new one is in place. A jar that doesn't fit the loader asks "Add anyway?" (mod-files.md, trap 2).
- Two enabled jars with one mod id show a warning row (trap 3).
- Every change is refused while the installation's game runs (`GameRunning`). The window is gone while the game runs
  (brief 09), so this guards core and the dev CLI: ask brief 10's `launch::is_running(installation_id)`.
- File picker: `rfd` 0.18.0 (MIT, needs Rust 1.92) in the app crate only, default features (the XDG portal over
  Wayland, no GTK). When it can't open (no portal, as under WSL), the screen says so and offers "Open mods folder"
  with the `open` crate brief 09 added.
- Dropped files: left out, unless the toolkit brief 08 picked gives them for free (a drop event carrying the path, so
  the only code is a call to `add_file`; iced reports them as window events, Slint 1.19.1 is unverified). Spend no time
  making drops work; say in the outcome which way it went.
- The list shows name, version, fit and the switch, sorted by name without case; no icons, no descriptions (resource
  use). A disabled mod stays in its place, greyed.

## Files you OWN

- The `mod mods;` line in `crates/core/src/lib.rs` (architecture.md: a brief registers its own modules and
  dependencies).
- `crates/core/src/mods/` (module root, `jar_meta.rs`, `folder.rs`; new), their tests. Test jars are built in the
  tests with the `zip` crate; no jar is committed.
- `crates/app/src/screens/mods.rs` (it replaces brief 09's placeholder) and its drawing in the toolkit glue, this
  brief's sentences in `crates/app/src/messages.rs`, `rfd` in `crates/app/Cargo.toml` and the workspace `Cargo.toml`.
- In `crates/cli/src/`: a new `mods` command (`list`, `enable`, `disable`, `remove`, `add`).
- `corpus/wiki/mod-files.md`, `corpus/wiki/engineering.md` (the `rfd` row), `corpus/wiki/status.md`, `corpus/log.md`.

## Files you must NOT touch

`crates/core/src/loader/` (call it), `crates/core/src/modplatform/`, `crates/core/src/installation/`, every other
screen, `LICENSE`, `README.md`. `deny.toml` only for license allowlist entries `rfd`'s tree needs, each
GPL-3.0-compatible and named in the outcome.

## What to do

1. **`jar_meta.rs`.** `read_mod(path) -> ModInfo { file_name, mod_id, name, version, made_for: Vec<&str>, enabled }`
   for the five formats, with the manifest reader and the lenient `mcmod.info` path.
2. **`folder.rs`.** `list(installation)`, `set_enabled(installation, file, bool)`, `remove(installation, file)`,
   `add_file(installation, source, replace: bool)`: each a job or a quick call per [architecture.md](../../wiki/architecture.md),
   each refusing with `GameRunning` while the game runs. `add_file` returns "needs confirmation" (replace, or doesn't
   fit) before it writes anything. Brief 18 installs downloaded jars through `add_file`, so keep it public.
3. **The screen.** Mods for the installation selected on Play, its name and loader on top. Each row: name, version,
   "Fits" or "Made for Forge" (the loader the jar names), the switch. A row menu: Remove, Show in folder. Buttons:
   Add from file, Open mods folder, Refresh. An installation without a loader shows "This installation has no loader,
   so mods won't load. Edit it to add Fabric or Quilt." above the list.
4. **Plain words** (all in `messages.rs`; errors use brief 01's kinds with this context, no new `ErrorKind`):
   - "Close Minecraft first: mods can't change while it runs."
   - "sodium.jar.disabled already exists next to sodium.jar. Remove one of them first."
   - "Remove Sodium? The file sodium-0.6.jar is deleted."
   - "Only .jar files are mods."
   - "This mod is made for Forge, and this installation uses Fabric. It won't load. Add anyway?"
   - "This installation already has Sodium (sodium-0.5.jar). Replace it with sodium-0.6.jar?"
   - "Two files hold Sodium: sodium-0.5.jar and sodium-0.6.jar. Remove one."
   - "Windows or an antivirus is holding sodium.jar. Close Minecraft and try again." (FileInUse)
   - "Prism Rust can't open a file picker here. Use Open mods folder and copy the file in."
5. **Dev CLI.** `prism-rust-cli mods list <installation>` prints name, version, fit, on or off, file name; the other
   subcommands do what the screen does, and `add` takes `--replace` and `--anyway`.
6. **Tests.** Jars built in tests for each format; a multi-loader jar shown under the installation's loader; no
   metadata; `${file.jarVersion}` with a manifest value wrapped over two lines; `mcmod.info` with a trailing comma, with
   a raw newline, as a list and as `modList`; `mods.toml` with and without a `neoforge` dependency; the fit table for
   all four loaders and none; switching both ways and the refusal when the target exists; add with a duplicate mod id,
   a duplicate name, a non-jar, a misfit; `GameRunning` for every change; no temp file left after a failed copy.

## Acceptance

- [ ] `cargo xtask check` passes; the tests above exist and pass.
- [ ] `cargo test -p prism-rust-core -- --ignored live_real_mod_jars`: real jars downloaded from Modrinth at test time
      into a temp folder (Fabric API for 1.21.1; a Quilt-only mod; a Forge 1.20.1 mod; a NeoForge 1.21.1 mod; a
      1.12.2 mod with `mcmod.info`; each found through Modrinth's API) give the name, version and loader that Modrinth
      lists for them, or the outcome explains each difference (a jar's version often differs from Modrinth's
      `version_number`, and old `mcmod.info` files often say `${version}`).
- [ ] Under WSLg, in a Fabric 1.21.1 installation: `mods add` puts in Fabric API from a file, a launch with `--offline`
      lists `fabric-api` in Fabric's mod list in `logs/latest.log`; `mods disable` then a second launch: it is gone
      from the list and the game still reaches the title screen.
- [ ] `bash corpus/lint.sh` passes.

## Owner steps

In a dev build on the Windows PC: open Mods for a Fabric installation, add a jar with the file picker (and by dropping
it, if drops were built), switch it off and on, remove it, and say how the screen felt.

## Outcome (2026-12-29)

**The Mods screen lists the jars of the installation picked on Play, and switches, adds and removes them.** The dev CLI has the
same as `mods list|enable|disable|remove|add`. Nobody has used the screen in a real window yet, and the system's file dialog
hasn't been opened: the pages were drawn into memory and looked at there, at 1280 x 720 and 960 x 600, in both builds.

| Acceptance | |
|---|---|
| `cargo xtask check` passes, and the brief's tests | yes, 531 tests. New: 20 in `mods/tests.rs`, one whole start with a script in Java's place, one of the dev CLI's commands, 9 of the screen, 7 of the window, one of the sentences and one of the desktop portal |
| `live_real_mod_jars` | yes: loader, id, name and version of five jars, with the differences below |
| A Fabric 1.21.1 installation with Fabric API, twice | yes, the lines are below. The games ran on a virtual X display (Xvfb) that no screen shows, drawn by the CPU and with the sound off, not in a WSLg window |
| The corpus lint passes | yes |
| Windows | core's 269 tests pass there and both programs build. The app was not started |

The lines in each `logs/latest.log`:

```text
after mods add
[23:56:46] [main/INFO]: Loading 54 mods:
	- fabric-api 0.116.19+1.21.1
[23:57:20] [Render thread/INFO]: Created: 1024x512x4 minecraft:textures/atlas/blocks.png-atlas

after mods disable
[00:01:06] [main/INFO]: Loading 4 mods:
[00:01:39] [Render thread/INFO]: Created: 1024x512x4 minecraft:textures/atlas/blocks.png-atlas
```

The second log doesn't have the word `fabric-api` in it. Both games were still running when they were stopped, with no crash
report.

Modrinth's words against the jars' own (Fabric API's are the same):

| Jar | The jar says | Modrinth says | Why |
|---|---|---|---|
| QSL for 1.20.1, Quilt only | Quilted Fabric API | Quilted Fabric API (QFAPI) / Quilt Standard Libraries (QSL) | the project's title is longer than the mod's name |
| JEI for Forge 1.20.1 and for NeoForge 1.21.1 | Just Enough Items | Just Enough Items (JEI) | the same |
| FoamFix 0.10.15 for 1.12.2 | unknown version | 0.10.15 | its `mcmod.info` has `@VERSION@`, which the build never filled in. The rule for `${version}` covers it now |

**What later briefs call** (`prism_rust_core::mods`):

```rust
accepted_loaders(&Installation) -> Vec<&'static str>     // Modrinth's words: a Quilt installation takes fabric too
ModInfo { file_name, mod_id, name, version, made_for, fit: Fit::{Yes, No, CantTell}, enabled }
ModInfo::read(path, &accepted) -> Result<ModInfo, Error>          doubles(&[ModInfo]) -> Vec<String>
ModStore::new(Arc<InstallationStore>)                             // one for the whole program: it is the turn and the cache
    .folder(&installation) -> PathBuf
    .list(&installation) -> Result<Vec<ModInfo>, Error>           // async, like the rest
    .set_enabled(&installation, file, bool) -> Result<String, Error>        // the file's new name
    .remove(&installation, file) -> Result<(), Error>
    .add_file(&installation, source, Allow { replace, misfit }) -> Result<Added, Error>
Added::{Done(file), Ask(Question)}                                Question::{Misfit { .. }, Replace { .. }}.sentence()
```

A downloaded jar goes in through `add_file`, whatever it was called in the temp folder. Every change is refused with
`ErrorKind::GameRunning` while the installation's game runs.

Private until a brief needs them: `jar_version` in `jar_meta.rs` reads a jar's manifest, the memory of files by name, size and
modification time is in `folder.rs`, and `ModStore` knows only the folders of installations, not a server's.

**Different from the brief:**

- **Dropping files on the window is left out.** The brief leaves it open.
- `add_file` takes two answers, not one: a jar can be for another loader and be there already.
- The question's sentences live in core, because the dev CLI prints them too.
- "Show in folder" opens the mods folder without the file selected. The crate that opens folders can't select one.
- `zbus` is a new line in the app's Linux dependencies, and was in the tree already. `rfd` answers the same for a dialog that was
  closed and for one that never opened, so the app asks the desktop first.
- Mods in a folder of `mods/`, and mods that are a `.zip`, aren't listed. Old Forge loads both.
