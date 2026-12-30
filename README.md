# Prism Rust

A launcher for Minecraft: Java Edition, written from zero in Rust. It's for a casual player who wants to press Play, add
a few mods, and run a small server for friends, on any computer that runs the game, old laptops included.

![Prism Rust's window: a sidebar with Play, Installations, Mods, Servers, Accounts and Settings, a sunset over purple mountains, and a large Play button beside the chosen installation](docs/images/play.webp)

**Status:** Early, with no release to download yet. On Linux the window has taken a new version from nothing to the game's
title screen; on Windows only the command-line tool has. It plays Minecraft 1.7.10 and newer, alone or with a mod loader:
Fabric, Quilt, Forge, or NeoForge from 1.20.1 on. Nobody has started NeoForge or 1.7.10 to 1.12.2 with it yet, with
Forge or without, or run a server past Mojang's EULA. Mojang has to approve a launcher before its players can sign in, and this one still
waits for that, so only a development build plays, offline. The [status page](corpus/wiki/status.md) says what is built and
what comes next.

## What it does

- **Installs the game by itself.** Pick a version and press Play. It downloads the game and the Java that version needs,
  checks every file, and picks up where a broken download stopped.
- **Keeps installations apart.** Each has its own version, mod loader, worlds, mods and memory.
- **Takes mods.** Find one on Modrinth and it comes with the mods it needs, or add one from a file. Switch a mod off without
  deleting it, and update one or all when Modrinth has a newer version.
- **Takes modpacks.** Pick one on Modrinth or open an `.mrpack` file, and it becomes an installation of its own.
- **Says why the game crashed,** in plain words and with what to try next: too little memory, a graphics driver, or the
  mod that the crash report names.
- **Makes a server on your own computer:** a vanilla one, or one with Fabric, Quilt, Forge or NeoForge and its mods, taken
  from an installation or a modpack file if you like. It shows the address your friends on the network join with, and a
  list of who may join, who is an operator and who is banned. If a mod stops the server from starting, it names the mod
  when the log does, and offers to switch it off. Nobody has started a server with a mod loader with it yet.

It wants to cost little: one download of each file, and no window while you play.
[The overview](corpus/wiki/overview.md) describes the finished launcher, and what it leaves out on purpose: news, a store,
versions older than 1.7.10, and updating itself.

## Screenshots

| Installations | A new installation |
|---|---|
| ![Four installations in a list, each with its version, its loader and buttons for Play, Edit, Open folder and Delete](docs/images/installations.webp) | ![The form for a new installation: name, version, snapshots, loader and memory](docs/images/new-installation.webp) |
| **Mods** | **Find mods** |
| ![The mods of one installation, each with its version, whether it fits the loader, and a switch; one is off. A green Find mods button on top](docs/images/mods.webp) | ![A search on Modrinth for lamp, with four mods that run in this installation, each with its author, a menu of versions and an Install button](docs/images/find-mods.webp) |
| **A server** | **After a crash** |
| ![A stopped server's page: Start waits for the switch that accepts Mojang's EULA, a line says which address friends join with, and below is the console](docs/images/server.webp) | ![A notice on the Play screen: the game ran out of memory, give it more or remove some mods, with buttons for the crash report and the game's output](docs/images/crash.webp) |

The mods, installations and addresses are invented, and the landscape is the launcher's own.
[How each picture was made](docs/images/shots.md).

## Run it locally

You need [rustup](https://rustup.rs), which fetches the right version of Rust by itself.

```bash
git clone https://github.com/gandolh/prism-rust.git
cd prism-rust
cargo run -p prism-rust --features dev-offline
```

That opens the window as a development build, which plays offline without an account. The first build takes several
minutes. The same launcher without a window, to list the versions and start one:

```bash
cargo run -p prism-rust-cli -- versions
cargo run -p prism-rust-cli -- launch 1.16.5 --offline Player
```

`prism-rust-cli --help` lists the other commands, for installations, mods, servers and accounts. Add
`--data-dir <folder>` to keep everything in one place that you can delete.

The checks are `cargo xtask check`. They need cargo-deny once: `cargo install --locked cargo-deny`.

## Project layout

| Path | What lives there |
|---|---|
| `crates/core` | Everything but the screens: versions, downloads, Java, loaders, mods, servers, accounts, starting the game |
| `crates/cli` | The command-line tool |
| `crates/app` | The window, drawn with Slint |
| `xtask` | The checks, the Windows builds and the release archives |
| `corpus/` | The project's wiki: decisions, research and the work briefs |

## Prism Launcher is the reference

[Prism Launcher](https://prismlauncher.org) ([source](https://github.com/PrismLauncher/PrismLauncher)) is where the ideas
come from: an installation is a folder of its own, built from a list of parts. Prism Rust reads its code to learn from
it, and a file with ported code keeps Prism's copyright notice.

Prism Rust is **not** Prism Launcher. It is not affiliated with, or endorsed by, the Prism Launcher project.

## Docs

- [docs/getting-started.md](docs/getting-started.md): every command, where files go, the checks and Windows builds
- [docs/architecture.md](docs/architecture.md): from Play to a running game, on one screen
- [docs/release.md](docs/release.md): how to build the two archives a player downloads
- [docs/README.md](docs/README.md): the index, with the wiki page for each question
- [corpus/index.md](corpus/index.md): the wiki, with every page listed
- [corpus/wiki/architecture.md](corpus/wiki/architecture.md): how the core, the tool and the window fit together
- [corpus/wiki/status.md](corpus/wiki/status.md): the order of the work

## License

GPL-3.0-only, the same license as Prism Launcher. The full text is in [LICENSE](LICENSE).

Not an official Minecraft product. Not approved by or associated with Mojang or Microsoft. The game files are downloaded
from Mojang's servers when a player installs a version; this project never redistributes them.
