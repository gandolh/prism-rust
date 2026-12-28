# Prism Rust

A launcher for Minecraft: Java Edition, written from zero in Rust. It's for a casual player who wants to press Play, add
a few mods, and run a small server for friends, on any computer that runs the game, old laptops included.

**Status:** Early. There is a window with a Play button, and a command-line tool for development. Both download and start
Minecraft 1.7.10 and newer on Linux and Windows, alone or with Fabric or Quilt; nobody has started 1.7.10 to 1.12.2 with
it yet. No account can sign in, so only a development build of the window plays. The
[status page](corpus/wiki/status.md) says what is built and what comes next.

```console
$ prism-rust-cli --help
Drives Prism Rust's core library without a window

Usage: prism-rust-cli [OPTIONS] <COMMAND>

Commands:
  paths         Print where the data folder and its cache are, and what may go wrong there
  versions      List Mojang's versions, newest first, and whether this build can play them
  loaders       List a mod loader's versions for a version of the game, newest first
  install       Download a version's game files, everything it needs but Java
  java          Download the Java a version needs, and say where it is
  installation  List, make and delete installations
  launch        Download what a version or an installation needs and start it
  sign-in       Sign in with a Microsoft account by typing a code on Microsoft's page. Nothing is saved
  accounts      List, add, choose and remove accounts
```

## What it does

Today, from the command line:

- Lists Mojang's versions and says which of them this build can play.
- Downloads a version, checks every file, and picks up where a broken download stopped.
- Fetches the Java that the version needs, so you don't install one.
- Puts Fabric or Quilt on it, when you pick one for an installation.
- Starts the game with a memory limit of your choice.

Planned, in this order: sign-in with a Microsoft account, mods and modpacks, and a server on your own computer with a list
of who may join. [The overview](corpus/wiki/overview.md) describes the finished launcher, and what it leaves out on purpose.

It wants to cost little: one download of each file, and no window while you play.

## Run it locally

You need [rustup](https://rustup.rs), which fetches the right version of Rust by itself.

```bash
git clone https://github.com/gandolh/prism-rust.git
cd prism-rust
cargo run -p prism-rust-cli -- versions
cargo run -p prism-rust-cli -- launch 1.16.5 --offline Player
```

`--offline` starts the game without an account, for trying a build. Sign-in has only run against a stand-in for
Microsoft's servers, because Mojang has to approve a launcher first. Add `--data-dir <folder>` to keep everything in one
place that you can delete.

The checks are `cargo xtask check`. They need cargo-deny once: `cargo install --locked cargo-deny`.

## Project layout

| Path | What lives there |
|---|---|
| `crates/core` | Everything but the screens: versions, downloads, Java, sign-in, starting the game |
| `crates/cli` | The command-line tool |
| `crates/app` | The window, drawn with Slint |
| `xtask` | The checks, and the Windows builds |
| `corpus/` | The project's wiki: decisions, research and the work briefs |

## Prism Launcher is the reference

[Prism Launcher](https://prismlauncher.org) ([source](https://github.com/PrismLauncher/PrismLauncher)) is where the ideas
come from: an installation is a folder of its own, built from a list of parts. Prism Rust reads its code to learn from
it, and a file with ported code keeps Prism's copyright notice.

Prism Rust is **not** Prism Launcher. It is not affiliated with, or endorsed by, the Prism Launcher project.

## Docs

- [docs/getting-started.md](docs/getting-started.md): every command, where files go, the checks and Windows builds
- [docs/architecture.md](docs/architecture.md): from `launch` to a running game, on one screen
- [docs/README.md](docs/README.md): the index, with the wiki page for each question
- [corpus/index.md](corpus/index.md): the wiki, with every page listed
- [corpus/wiki/architecture.md](corpus/wiki/architecture.md): how the core, the tool and the window fit together
- [corpus/wiki/status.md](corpus/wiki/status.md): the order of the work

## License

GPL-3.0-only, the same license as Prism Launcher. The full text is in [LICENSE](LICENSE).

Not an official Minecraft product. Not approved by or associated with Mojang or Microsoft. The game files are downloaded
from Mojang's servers when a player installs a version; this project never redistributes them.
