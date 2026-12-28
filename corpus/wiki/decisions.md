---
summary: Locked calls for Prism Rust, made 2026-12-21, 2026-12-22 and 2026-12-27 with the owner, each with what was rejected and why. Rust written from zero (not Java, not a Prism fork, not a launcher library, not Rattle); Prism Launcher as the reference and GPL-3.0-only; the name Prism Rust; Forge and NeoForge installed in the client by running the installer's steps (no metadata server); Mojang's Java runtimes only; Slint 1.19.1 as the UI toolkit, picked without the measuring; a copy of its window backend without zbus, undone on 2026-12-28; official-launcher screens; offline profiles only in dev builds and the dev CLI; Modrinth first and CurseForge behind its key; no CI; Windows builds with llvm-mingw, never with Microsoft's CRT and SDK. Read before proposing another language, a fork, a dependency on someone's server, a different UI stack or an MSVC build.
updated: 2026-12-28
---

# Decisions

Each entry is hard to reverse, surprising without context and a real trade-off. Changing one needs an
explicit revisit and a `log.md` entry.

## Rust, written from zero (2026-12-21)

The owner wanted Rust (or Java, if clearly better) and a launcher that is very light, and chose to
write it from zero rather than build on a launcher library.

- Rejected **Java**: the game already runs in its own JVM, so a Java launcher puts a second one beside
  it. A native Rust binary has no runtime.
- Rejected **forking Prism Launcher and rewriting it**: about 117,000 lines of C++ in 779 files, 39% of
  it interface, with Qt's object model in 135 headers outside the interface. A file-by-file port copies
  a Qt-shaped design into Rust; a piece-by-piece replacement keeps C++, Qt and Prism's screens alive
  for the whole migration, and the official-launcher screens would arrive last.
- Rejected **launcher libraries** (portablemc, lighty-launcher, Nitrolaunch, Modrinth's app-lib, the
  `@xmcl` packages): the owner's call. They stay useful as code to read.
- Rejected **Rattle**: it builds for x86-64 Linux only and is an unmaintained research preview.

## Prism Launcher as the reference, GPL-3.0-only (2026-12-21)

Prism's concepts, file formats and behaviour guide the design. The license is Prism's own,
GPL-3.0-only, so a tricky piece of Prism's code can be ported with its copyright notice.

- Rejected **MIT or Apache-2.0**: either would bar porting Prism's GPL code.
- Prism's meta scripts are Ms-PL, which can't be combined with GPL code: read, never copied.

## The name Prism Rust (2026-12-21)

The owner chose it, after being told that Prism asks derived projects not to imply its endorsement.
The README says plainly that Prism Rust isn't Prism Launcher and isn't affiliated with or endorsed by
it. The name also goes to Mojang's review form, which bans names containing "Minecraft", "Mojang",
"Microsoft", "Live", "Xbox", "Discord" or "Hypixel".

- Rejected: Tinderbox and Kindling, the estate-style names offered.

## Forge and NeoForge are installed in the client (2026-12-21)

The launcher reads a Forge or NeoForge installer's `install_profile.json` and runs its processors
with a Mojang Java runtime, the way the official installer does
([mod-loaders.md](mod-loaders.md)).

- Rejected **our own metadata server** (Prism's model): every player would depend on a server we keep
  running.
- Rejected **Prism's metadata server and ForgeWrapper**: not ours to depend on.

## Mojang's Java runtimes only (2026-12-21)

Each game version names its Java runtime component; the launcher downloads exactly that one from
Mojang's runtime manifest ([launching.md](launching.md)).

- Rejected **detecting a Java already installed**: wrong versions, broken installs and support
  questions a casual player can't answer.

## The UI toolkit is Slint 1.19.1 (2026-12-21, picked 2026-12-27)

The controller picked Slint over iced 0.14.0 from the facts in [ui-toolkit.md](ui-toolkit.md):

- a stable 1.x API, while each iced release breaks its own;
- `ListView` makes only the rows on screen, which the version and mod lists need; iced 0.14 builds every
  row;
- a CPU renderer that redraws only what changed, for old GPUs, virtual machines and broken drivers;
- AccessKit is built in, for the day screen readers are wanted.

A rule written before anyone measured was meant to pick: a gate, then idle memory on Windows, then the
size of the exe. It was never run. The owner dropped the measuring on 2026-12-27 ("just skip the
measuring, assume that it's decent and that we should optimize as much as we can"), so no number says
that Slint uses less memory than iced. The core links no toolkit, so the choice can still be undone.

- Rejected **iced**: the four points above. Its sketch built for both systems and drew the whole screen.
- Rejected **egui**: no built-in CPU renderer.
- Rejected **Tauri and Electron**: each runs a browser engine beside the launcher.
- Rejected **Qt**: C++, and the reason not to fork Prism.

## A copy of Slint's window backend, without zbus (2026-12-27)

**Undone on 2026-12-28** ([brief 36](../briefs/done/36-slints-own-window-backend-again.md)): the advisory now lists zbus
5.19.1 as fixed too, and Slint's published crate takes that version. The app uses the published crate, with no `ignore` line,
and what follows is the record.

`zbus` 5 can be cut off from D-Bus by one bad message (RUSTSEC-2026-0724, published 2026-12-26), and only 6.9.0 has the
fix. On Linux Slint 1.19.1's winit backend needs zbus 5 and has no feature to turn it off. The controller took a copy of
that crate with two edits that remove zbus, by the owner's rule: a package with a fault is dropped or replaced by a
tested override before its fault is accepted. The cost: on Linux the app no longer follows the desktop's theme, accent
colour, font size, cursor blink and double-click time, and each Slint update needs a new copy. It goes when a Slint
release asks for a fixed zbus (a todo watched for that).

- Rejected **a dated `ignore` line in `deny.toml`**: the cheapest, but it accepts the fault.
- Rejected **waiting for Slint**: its master branch still asks for zbus 5.14.
- Not possible: **zbus 6.9.0 under Slint's code**. The feature that Slint asks for is gone from it.

## Official-launcher screens, not Prism's grid (2026-12-21)

The owner asked for a launcher "similar to the original one": a sidebar and a Play screen with an
installation picker and a large Play button. Prism's ideas sit underneath; its look does not.

## Offline profiles in development builds only (2026-12-21, revisited the same day)

The owner asked for a playable version early, and sign-in waits on Mojang's approval. So:

- The dev CLI always has `launch --offline <name>`.
- The app has an offline profile only in a **dev build**, made with the cargo feature `dev-offline`.
  `cargo xtask dist` never enables it, so no release carries it. The owner's play-tests use dev builds.
- In release builds, once sign-in exists, an offline profile is allowed only after a Microsoft account
  that owns the game has been added, as Prism does.

Rejected **an offline mode for everyone**: it plays the game without proof of purchase and puts the
Mojang approval at risk. Rejected **no offline profile in the app until approval** (the first plan): the
window couldn't start the game for days or weeks, against the owner's ask. Revisited after the plan
review of 2026-12-21.

## Modrinth first, CurseForge behind its key (2026-12-21)

Modrinth's API needs only a User-Agent that names the launcher. CurseForge needs a key it approves,
and its authors can block launcher downloads, which then go on a manual-download list. CurseForge
briefs wait in `briefs/blocked/` until the key exists.

## No CI (2026-12-21)

Releases are built locally by an `xtask`; the repo holds no GitHub Actions or other GitHub-specific
automation. An estate-wide rule.

## Windows builds use llvm-mingw, not MSVC (2026-12-22)

Prism Rust is built for Windows from WSL with llvm-mingw, for Rust's `x86_64-pc-windows-gnullvm` target
([windows-builds.md](windows-builds.md)). Every tool in it is open source, and
nothing is installed on Windows. Prism ships a MinGW build too, beside its MSVC one.

- Rejected **MSVC**, through `cargo-xwin` or Visual Studio's Build Tools: the owner declined the licence
  Microsoft puts on its CRT and SDK.
- The cost: debug symbols are DWARF, which WinDbg can't read, and most Windows crates are tested on MSVC
  first. A crate that builds only with MSVC, as Slint's Skia renderer does, can't be used.
