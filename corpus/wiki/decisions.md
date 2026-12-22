---
summary: Locked calls for Prism Rust, made 2026-12-21 and 2026-12-22 with the owner, each with what was rejected and why. Rust written from zero (not Java, not a Prism fork, not a launcher library, not Rattle); Prism Launcher as the reference and GPL-3.0-only; the name Prism Rust; Forge and NeoForge installed in the client by running the installer's steps (no metadata server); Mojang's Java runtimes only; the UI toolkit picked by a measured Slint-or-iced spike; official-launcher screens; offline profiles only in dev builds and the dev CLI; Modrinth first and CurseForge behind its key; no CI; Windows builds with llvm-mingw, never with Microsoft's CRT and SDK. Read before proposing another language, a fork, a dependency on someone's server, a different UI stack or an MSVC build.
updated: 2026-12-22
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

## The UI toolkit is Slint or iced, picked by a measured spike (2026-12-21)

Both draw natively and both can fall back to a CPU renderer, which old GPUs, virtual machines and
broken drivers need. Brief 08 builds the same screen in each, measures it on Windows and Linux and
picks by the four-step rule in [ui-toolkit.md](ui-toolkit.md) (a gate, then Windows idle memory on the
GPU, then on the CPU renderer, then exe size); the owner is told, not asked.

- Rejected **egui**: no built-in CPU renderer.
- Rejected **Tauri and Electron**: each runs a browser engine beside the launcher.
- Rejected **Qt**: C++, and the reason not to fork Prism.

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
([engineering.md](engineering.md), "Windows builds from WSL2"). Every tool in it is open source, and
nothing is installed on Windows. Prism ships a MinGW build too, beside its MSVC one.

- Rejected **MSVC**, through `cargo-xwin` or Visual Studio's Build Tools, by the owner: the licence of
  Microsoft's CRT and SDK allows those files "solely with Visual Studio".
- The cost: debug symbols are DWARF, which WinDbg can't read, and most Windows crates are tested on MSVC
  first. A crate that builds only with MSVC, as Slint's Skia renderer does, can't be used.
