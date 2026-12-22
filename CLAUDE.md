# prism-rust

Prism Rust: a Minecraft: Java Edition launcher written from zero in Rust, for the casual player who
starts the game, adds mods or a modpack, and runs a small server for friends, on any computer. Prism
Launcher is the reference for its ideas. Started on 2026-12-21 from an empty repo. Read
[corpus/index.md](corpus/index.md) first.

## Commands

- `cargo xtask check`: rustfmt, clippy, the tests and cargo-deny, stopping at the first failure. The
  gate before the commit that ends a brief.
- `cargo xtask fast`: rustfmt and clippy only, for commits mid-brief.
- `cargo run -p prism-rust-cli -- <command>`: the dev CLI. `--data-dir <path>` keeps everything in that
  folder, `-v` prints debug messages, `--help` lists the commands.
- `cargo test -p prism-rust-core`: the core's tests, without the app.
- `cargo test -- --ignored <name>`: one live test, against the real services.
- `cargo xtask fixtures`: records the metadata the tests read again, from the real servers.
- `cargo xtask win [--release] <args>`: under WSL, builds the dev CLI and the app for Windows and runs the
  dev CLI there with these arguments. Its data stays in `%LOCALAPPDATA%\PrismRustDev`. `--build-only`
  stops before the run.
- `cargo xtask win test [-p <package>] [<name>]`: runs tests on Windows, the core's by default.

rustup fetches the pinned toolchain by itself. `cargo xtask check` needs cargo-deny once per machine:
`cargo install --locked cargo-deny`. `cargo xtask win` needs llvm-mingw and a Rust target once: the
commands are in [engineering.md](corpus/wiki/engineering.md) ("Windows builds from WSL2").

## Hard rules

- **No secrets.** The Microsoft (Azure) client ID and the CurseForge API key are injected at build time
  from the environment and never committed, logged or printed. Refresh tokens live in the OS keyring,
  never in a file.
- **Nothing personal.** No machine paths, account names, domains or emails in anything committed.
- **Prism is a reference, not a source tree.** Take its concepts, file formats and behaviour freely.
  Code ported from Prism keeps Prism's copyright notice at the top of the file and says which Prism
  file it came from. Never take Prism's name, icons, art or branding, and never present Prism Rust as
  Prism Launcher. Prism's meta scripts are Ms-PL, which can't be combined with GPL code: read them,
  never copy them.
- **Mojang's files are never redistributed.** The game, its assets and the Java runtimes download from
  Mojang's servers on the player's machine. No Mojang art in the app.
- **No launcher libraries.** Everything Minecraft-specific is our own code. General crates (HTTP,
  JSON, zip, hashing, the UI toolkit) are fine; a new dependency is added to
  [corpus/wiki/engineering.md](corpus/wiki/engineering.md) with its reason.
- **Offline profiles live in development builds only.** The dev CLI has `launch --offline <name>`; the
  app has one only when built with the `dev-offline` feature, which `cargo xtask dist` never enables.
  In release builds, an offline profile is allowed only once a Microsoft account that owns the game has
  been added (Prism's rule).
- **Resource use is a feature.** The UI thread never blocks; the window is torn down while the game
  runs; no background work when idle.
- **No CI.** Don't add GitHub Actions, runners or other GitHub-specific automation. Releases are built
  locally.
- **Builders commit locally.** Pushing is the controller's job, after a secret scan.
- **English** in everything written into the repo.

## brief-board

Brief progress goes on brief-board. Run `brief-board guide` before you
start or resume a brief, and follow it.
