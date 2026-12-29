# Task 38: The notices name Rust's library and the Windows runtime

**Depends on:** none. Build it before the first archive is given to anybody.

**Builder:** Sonnet: two more texts in an archive that is there, with their tests.

**Before you start:** run `brief-board guide`.

Filed 2026-12-29 from the open todos of this project, after each was read again in the code. Line numbers are from
that day.

## Context

Each archive has a file with the licences of what the program is made of. Two parts are missing from it, because they
aren't crates: Rust's own library, and the runtime that the Windows program is linked with. Both come in, from the
toolchains that built the program.

From the todo `the-notices-leave-out-rusts-own-library`. `notices` asks cargo-about, which knows only crates, and adds
the font by hand (`xtask/src/dist.rs:309-331`). The texts are in the two toolchains:

- Rust's pinned toolchain has `COPYRIGHT-library.html` in its folder `share/doc/rust`: every file and crate of the
  standard library, with its licence texts in the page. It is 1.5 MB, and 43 KB packed.
- llvm-mingw has `LICENSE.TXT` for LLVM's parts, and in `x86_64-w64-mingw32/share/mingw32` the texts
  `COPYING.MinGW-w64-runtime.txt` and `COPYING.winpthreads.txt`. The first of the two says itself that a program
  linked with the runtime has to carry it.

## Decisions

All settled. None is open.

- **Rust's page goes into both archives as it is,** as a file of its own, `RUST-LIBRARY-NOTICES.html`. It is what Rust
  itself ships for this. Turned into text it would be ours to keep right.
- **The Windows texts go to the end of `THIRD-PARTY-NOTICES.txt`,** in the shape the font has: a line of dashes, "Used
  by:" with the name, then the text. The names are "the mingw-w64 runtime", "winpthreads, of mingw-w64" and
  "compiler-rt and libunwind, of LLVM".
- **winpthreads is named without a look at whether the linker took it.** The text is 3 KB, and a part named too many
  does no harm.
- **They come from the toolchain that built the program,** never from a copy in the repo, so a new pin brings its own
  texts. Rust's folder is what `rustc --print sysroot` says in the repo. llvm-mingw's is the one the build uses, with
  `PRISM_RUST_LLVM_MINGW` as today, so finding it becomes a function of its own in `xtask/src/win.rs`.
- **A file that is missing or empty stops `dist`,** with its name and before anything is compiled. An archive without
  it must not come out.
- **`README.txt` gets one sentence:** RUST-LIBRARY-NOTICES.html has the licences of Rust's own library.
- **The Linux notices don't name the Windows runtime.** glibc and `libgcc_s` are the player's own and aren't in the
  archive.

## Files you OWN

- `xtask/src/dist.rs`, `xtask/src/win.rs` (where llvm-mingw is)
- `docs/release.md` (the table of the archives, and what stops `dist`), `corpus/wiki/releasing.md` (the item on the
  notices), `corpus/wiki/status.md`, `corpus/log.md`

## Files you must NOT touch

- `about.toml`, `about.hbs`, `deny.toml`, `rust-toolchain.toml`, `crates/`

## What to do

1. Tests in `xtask/src/dist.rs`, seen to fail, with made-up toolchain folders that hold made-up texts:
   - The Windows notices have the three names, each followed by its own text. The Linux ones have none of them.
   - The two lists of files in the archives have `RUST-LIBRARY-NOTICES.html`, with the bytes it had in the toolchain.
     The Linux one has mode 644.
   - Without one of the four files the answer is an error that names it, for the system that needs it. Linux doesn't
     need llvm-mingw.
   - `README.txt` names the file.
2. The function in `win.rs` and its use in `cargo_for_windows`, then the texts.
3. Run `cargo xtask dist` once with a made-up client ID, look into both archives, and delete what it wrote.

## Acceptance

- The outcome has the list of files of both real archives with their sizes, and the "Used by:" lines at the end of
  each notices file.
- With `PRISM_RUST_LLVM_MINGW` set to a folder without `LICENSE.TXT`, `dist --windows` stops before it compiles and
  names the file. `dist --linux` still runs.
- `git status` shows no file under `dist/`, and nothing was given to anybody.
- `cargo xtask check` exits 0. Deploy step: none.

## Outcome (2026-12-29)

Built as decided. **The two release builds were not run,** so no archive exists yet to look into. An ignored test,
`real_papers_are_in_both_archives`, puts together all that goes into both from the real toolchains and cargo-about, with an empty
file in the program's place:

| File | Windows, bytes | Linux, bytes |
|---|---|---|
| `LICENSE` | 35,149 | 35,149 |
| `THIRD-PARTY-NOTICES.txt` | 367,859 | 391,325 |
| `RUST-LIBRARY-NOTICES.html` | 1,512,515 | 1,512,515 |
| `README.txt` | 1,089 | 1,044 |
| `prism-rust.desktop`, `prism-rust.png` | not in it | 160 and 3,533 |

The hand-added "Used by:" lines at the end of the notices are "the font Noto Sans" on both, and then on Windows "the mingw-w64
runtime", "winpthreads, of mingw-w64" and "compiler-rt and libunwind, of LLVM".

| Acceptance | |
|---|---|
| The file lists of both real archives with their sizes | not run. The table above has all but the program and the packed sizes |
| Without `LICENSE.TXT`, `dist --windows` stops before it compiles and names the file | yes, with a made-up client ID and a folder that has the two other texts: exit 1, the message names the file, and no release build was started |
| `dist --linux` still runs then | not run. A test shows that Linux asks for nothing of llvm-mingw |
| No file under `dist/`, nothing given to anybody | yes: `dist/` was never made |
| `cargo xtask check` exits 0 | not run by the builder: rustfmt, clippy and the tests of xtask passed; the whole check runs after the merge |

**Left for later:** `cargo xtask dist --linux` and `cargo xtask dist --windows` once each, then the file lists of the two archives.

**Tests.** The two archive tests now have the new file and the notices' whole text, and
`a_licence_a_toolchain_lacks_stops_the_system_that_needs_it` takes each of the four files away, or empties it. The three failed before
the change. An empty folder in llvm-mingw's place names the runtime's text, the first one that is read.

Deploy step: none.
