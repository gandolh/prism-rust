# Getting started

The [main README](../README.md#run-it-locally) has the short version. `cargo run -p prism-rust --features dev-offline` opens
the window, as a development build that plays without an account; everything else here goes through the dev CLI.

## Prerequisites

- [rustup](https://rustup.rs). It fetches the pinned toolchain from `rust-toolchain.toml` by itself.
- A network that reaches Mojang's servers, for anything but `paths` and a second `versions`. A mod loader needs its own
  servers too, and `mods search` and `mods install` need Modrinth's.
- For `cargo xtask check` only: `cargo install --locked cargo-deny`, once per machine.

The first build compiles every dependency and takes several minutes; later ones take seconds. On Linux with X11 the window needs
`libxkbcommon-x11`, which a desktop usually has. A bare machine may not: on Ubuntu it is the package `libxkbcommon-x11-0`.

## The dev CLI

`cargo run -p prism-rust-cli -- <command>`. After a build the program is `target/debug/prism-rust-cli`.

| Command | What it does |
|---|---|
| `paths` | Prints where the data folder and its cache are, and what may go wrong there |
| `versions` | Lists Mojang's releases, newest first, and which this build can play; `--all` adds snapshots and the rest |
| `loaders <fabric, quilt, forge or neoforge> <version>` | Lists the mod loader's versions for a version of the game, newest first, and which one is recommended |
| `loaders install <forge or neoforge> <version>` | Installs the game, its Java and the loader, and says where the log of its setup is; `--version <version>` for another than the recommended one |
| `install <version>` | Downloads the game files, everything but Java; `--repair` checks them all again |
| `java <version>` | Downloads the Java that version needs and says where it is |
| `installation list`, `create <name> --version <version>`, `delete <id>` | Lists, makes and deletes installations: a version with worlds and memory of its own. `create` takes a mod loader with `--loader <fabric, quilt, forge or neoforge>`, and `--loader-version <version>` for another than the recommended one |
| `mods list <id>`, `add <id> <file>`, `enable`, `disable`, `remove` | Lists an installation's mods and changes them. `add` copies a `.jar` file in; a mod made for another loader needs `--anyway` |
| `mods search <id> <text>`, `mods install <id> <slug>` | Finds mods on Modrinth that run in the installation, and installs one with the mods it needs; `--version <version id>` for another than the newest |
| `server create`, `list`, `accept-eula`, `properties`, `start`, `delete` | Makes a server on this computer and runs it in the terminal, where what you type goes to its console. It starts only after you have accepted Mojang's EULA for it yourself. `create` takes a mod loader with `--loader <fabric, quilt, forge or neoforge>`; Forge from 1.17 on. `start <id> --join <installation>` also starts the game and joins |
| `server lan` | Prints the addresses at which friends on your network find this computer |
| `launch <version> --offline <name>` | Downloads what is missing and starts the game; `--memory <MiB>` and `--game-dir <path>` change how, and `--installation <id>` in place of the version starts an installation |
| `sign-in` | Signs in with a Microsoft account by a code typed on Microsoft's page. Nothing is saved |
| `accounts list`, `add-offline <name>`, `use <id>`, `remove <id>`, `keyring-check` | Lists, adds, chooses and removes accounts, and tries out the system's password store |

`-v` prints debug messages, and `--data-dir <path>` keeps everything in one folder of your choice, which is the easy way
to try things and delete them again.

`sign-in` answers "Sign-in isn't available in this build" unless the build had a Microsoft client ID in
`PRISM_RUST_MSA_CLIENT_ID`. None is in the repo.

## Where files go

By default the system's data folder for apps, under `prism-rust` on Linux and `PrismRust` on Windows; `paths` prints the
exact place. A file named `portable.txt` beside the program keeps everything beside it instead.

## Checks

| Command | What it runs |
|---|---|
| `cargo xtask check` | rustfmt, clippy, the tests and cargo-deny, stopping at the first failure |
| `cargo xtask fast` | rustfmt and clippy only |
| `cargo test -p prism-rust-core` | The core's tests |
| `cargo test -- --ignored <name>` | One live test, against the real services |

The tests need no network: they read files recorded from Mojang's servers, in `crates/core/tests/fixtures/`.
`cargo xtask fixtures` records them again. There is no CI, so run the checks by hand.

## Windows

`cargo xtask win <args>` builds for Windows from WSL and runs the dev CLI there. It needs llvm-mingw and one Rust
target, once: [windows-builds.md](../corpus/wiki/windows-builds.md).
