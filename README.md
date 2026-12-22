# Prism Rust

A launcher for Minecraft: Java Edition, written in Rust. It is for the casual player who wants to start
the game, add mods or a modpack, and run a small server for friends, on any computer, including an old
one.

**Status:** early development. The dev CLI installs and starts vanilla Minecraft 1.13 and newer, on Linux and
Windows; there is no window yet. The plan, the research behind it and the numbered work briefs live in
[`corpus/`](corpus/index.md). Start with [the overview](corpus/wiki/overview.md) and
[where the work stands](corpus/wiki/status.md).

## Written from zero, with Prism Launcher as the reference

Prism Rust is written from scratch. [Prism Launcher](https://prismlauncher.org)
([source](https://github.com/PrismLauncher/PrismLauncher)) is the reference for its ideas: installations
as self-contained folders, an installation built from a list of version components, a metadata file
for each mod, and a list of mods to download by hand when their authors block launchers. Prism Rust
borrows those concepts and reads Prism's code to learn from it; where code is ported, the file keeps
Prism's copyright notice.

Prism Rust is **not** Prism Launcher. It is not affiliated with, or endorsed by, the Prism Launcher
project.

## License

GPL-3.0-only, the same license as Prism Launcher. The full text is in [LICENSE](LICENSE).

## Not an official Minecraft product

Not an official Minecraft product. Not approved by or associated with Mojang or Microsoft. The game
files are downloaded from Mojang's servers when a player installs a version; this project never
redistributes them.
