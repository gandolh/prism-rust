# Task 04: Windows builds from this machine

**Depends on:** brief 03, in `done/`.

**Builder:** Opus: toolchain work with no fixed answer, where knowing when a route has failed matters as much as the build.

**Before you start:** run `brief-board guide`.

## Context

The development machine is WSL2 on the owner's Windows PC. Windows is a first-class platform
([overview.md](../../wiki/overview.md)), yet nothing has run there: this machine has no Windows Rust target,
mingw, clang, NASM, CMake or wine, and no sudo. This brief finds a build route that needs no admin rights,
wraps it in `cargo xtask win`, and proves it: the dev CLI built for Windows runs `versions` on Windows
through WSL interop and prints the same list as on Linux. That one run also proves aws-lc-rs built for
Windows and TLS through Windows' own certificate store (rustls-platform-verifier). From here on, every
brief that names Windows builds with this route.

Read [engineering.md](../../wiki/engineering.md) (Windows builds from WSL2; Quality gates; the traps on
console windows and MAX_PATH), [ui-toolkit.md](../../wiki/ui-toolkit.md) (Builds: brief 08's spike builds both
toolkits through this route, and Slint's Skia renderer is avoided) and
[architecture.md](../../wiki/architecture.md) (Checks). Prism builds natively on Windows with CMake; nothing
there to read.

## Decisions

- **Order and time box:** route A, then route B, each limited to two hours of attempts, counted from its
  first install step. A route that hasn't produced a working `versions` run on Windows inside its two hours
  has failed; write down how far it got and why it stopped. Route A runs only if the controller's dispatch
  message says the owner agreed to Microsoft's license (Owner steps); without that answer, start at route B.
- **Route A, cargo-xwin** for `x86_64-pc-windows-msvc`: LLVM from the newest official release tarball for
  Linux x64 on the llvm-project GitHub releases page, unpacked in a folder under the home folder; xtask puts
  its `bin` on `PATH` for the build only (no shell profile edits). `cargo install --locked cargo-xwin`;
  `rustup target add x86_64-pc-windows-msvc` (per user, inside the pinned toolchain). cargo-xwin downloads
  the MSVC CRT and the Windows SDK into its cache and accepts Microsoft's license for them on the owner's
  behalf, as its README says: that is why the owner agrees first. Record it in engineering.md. If aws-lc-sys asks for NASM, set `AWS_LC_SYS_PREBUILT_NASM=1` (its prebuilt objects); if
  it asks for CMake, use CMake's official Linux tarball unpacked under the home folder.
- **Route B, building on Windows** from a copy of the repo on the Windows drive. rustup per user: fetch
  `rustup-init.exe` from rustup's official site with PowerShell, run `rustup-init.exe -y --profile minimal
  --default-toolchain none --no-modify-path`; the repo's `rust-toolchain.toml` then installs 1.100.1. Host:
  MSVC when `vswhere.exe` (in `%ProgramFiles(x86)%\Microsoft Visual Studio\Installer`) reports the Build
  Tools already installed; otherwise `x86_64-pc-windows-gnu`, with llvm-mingw's portable zip (unpacked in the
  Windows user's profile, no installer) as the C compiler. xtask copies the repo without `target/` and `.git`,
  skipping files that didn't change, and runs cargo through `cmd.exe` with its working directory on the
  Windows drive.
- **Never** start the Visual Studio installer or anything that asks for admin rights; if rustup-init offers to
  install Visual Studio, decline. No system-wide installs, no change to the Windows `PATH`, no shell profile
  edits.
- **If both routes fail,** the brief stops there: the outcome says how far each got, and the Owner steps
  below go to the controller. `cargo xtask win` is written once a route works.
- **`cargo xtask win [--release] <args...>`** builds `prism-rust-cli` and `prism-rust` for Windows by the
  working route, copies both exes to the Windows dev folder, writes `portable.txt` beside them (so the dev
  data folder lives there and never touches a player's `%LOCALAPPDATA%\PrismRust`), then runs
  `prism-rust-cli.exe <args...>` from that folder through interop, passing output and exit code through.
  `--build-only` stops after the copy.
- **The Windows dev folder** is `%LOCALAPPDATA%\PrismRustDev`, found at run time (`cmd.exe /c echo
  %LOCALAPPDATA%` run with its working directory on the Windows drive, so cmd doesn't complain about a UNC
  path, then `wslpath`), overridable with `PRISM_RUST_WIN_DIR`. No Windows path is written into the repo.
  The short folder keeps game paths far from MAX_PATH.
- **`cargo xtask win test [-p <package>]`** runs test binaries on Windows: route A through
  `CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUNNER` pointing at an xtask helper that copies the test exe into the
  dev folder and runs it there; route B with `cargo test` on the Windows copy. This runs brief 01's
  `cfg(windows)` tests (OS error codes, file locks, retries) on real Windows. `wiremock` binds `127.0.0.1`
  there as on Linux. Fixtures travel inside the test binaries (brief 03 loads them with `include_str!`);
  route A passes `--skip snapshot_` to the test binary, since insta finds its files through Linux paths
  compiled in, and the outcome says how many were skipped. Route B runs them all.
- Outputs from Windows are compared with `\r` stripped.
- A build failure in core or cli caused by Windows-only code is fixed in that module, the smallest fix, named
  in the outcome note; no other change to core or cli.

## Files you OWN

- `xtask/src/win.rs` and its line in `xtask/src/main.rs`; `.cargo/config.toml` (a `[target.x86_64-pc-windows-msvc]`
  section only, if the route needs one)
- Root `CLAUDE.md`, the Commands section: `cargo xtask win`
- `corpus/wiki/engineering.md` (Windows builds from WSL2: the route that works, tool versions, the
  commands, clean and incremental build times, exe sizes, what failed and why),
  `corpus/wiki/ui-toolkit.md` (Builds: one line pointing at that section), `corpus/wiki/status.md`,
  `corpus/log.md`

## Files you must NOT touch

Core and cli sources except a Windows-only build fix (Decisions); `xtask/src/fixtures.rs`; `LICENSE`,
`README.md`; on Windows, anything outside the dev folder, the per-user rustup and cargo folders and the
llvm-mingw folder.

## What to do

1. Route A, if the owner agreed: LLVM tarball, cargo-xwin, the target; `cargo xwin build --target x86_64-pc-windows-msvc -p
   prism-rust-cli -p prism-rust`. Copy the cli exe to the dev folder by hand and run `versions` through interop.
2. Route B as above, only if route A failed inside its two hours or the owner didn't agree.
3. Write `cargo xtask win` and `cargo xtask win test` around the route that works.
4. Run brief 01's and 03's tests on Windows; fix only what Windows-only code breaks.
5. Write engineering.md's Windows section: replace the comparison table's guesses with what happened, and
   add the commands a later brief uses ("built with the route in brief 04" means these).

## Acceptance

- [x] `cargo xtask check` passes.
- [x] `cargo xtask win versions > <scratch>/win.txt` and `cargo run -p prism-rust-cli -- versions >
      <scratch>/linux.txt` (a scratch folder outside the repo): `diff <(tr -d '\r' < <scratch>/win.txt)
      <scratch>/linux.txt` prints nothing, and the stderr header names `windows x86_64` and a `10.0.<build>`
      version. The manifest came over HTTPS on Windows, so aws-lc-rs and the platform verifier work there.
- [x] `cargo xtask win paths` names the dev folder as the data folder, in portable mode.
- [x] `cargo xtask win test -p prism-rust-core` passes on Windows, including the `cfg(windows)` tests.
- [x] engineering.md records the route, both build times and both exe sizes.
- [x] `bash corpus/lint.sh` passes.

## Owner steps

Before the builder session: the controller asks the owner whether they agree to the license for
Microsoft's MSVC CRT and Windows SDK, which cargo-xwin accepts on their behalf when it downloads them
(route A). The answer goes in the dispatch message; without a yes, the builder takes route B.

Only if both routes fail. In PowerShell on the Windows PC (the first command shows Microsoft's installer and
asks for admin rights):

```powershell
winget install --id Microsoft.VisualStudio.2022.BuildTools --override "--passive --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
winget install --id Rustlang.Rustup
```

Then tell the controller; the brief resumes at route B with the MSVC host.

## Outcome (2026-12-22)

Built, by a route this brief doesn't list. The owner rejected the license for Microsoft's CRT and SDK
before the start, so route A was closed. The controller put a new one first: llvm-mingw in WSL, for the
target `x86_64-pc-windows-gnullvm`. It worked at the first try, four minutes after the download began, so
route B was never tried. The decision is in [decisions.md](../../wiki/decisions.md).

**Acceptance.** `cargo xtask check` passes with 119 tests, three of them new, in `xtask/src/win.rs`. With an
empty cache, `cargo xtask win versions` printed the same 78 lines as Linux, under the header "Prism Rust on
windows x86_64, version 10.0.26300": the list came over HTTPS, checked by aws-lc-rs and Windows'
certificate store. The release build prints the same. `cargo xtask win paths`:

```text
Data folder:   %LOCALAPPDATA%\PrismRustDev
Cache folder:  %LOCALAPPDATA%\PrismRustDev\cache
Portable mode: on
```

`cargo xtask win test -p prism-rust-core`: 106 passed, none failed, two `snapshot_` tests skipped. The three
`cfg(windows)` tests (error codes, a file another program holds, the build number) compiled and passed as
they were written. No line of core or cli had to change.

**The commands, the versions, the times and the sizes** are in
[engineering.md](../../wiki/engineering.md) ("Windows builds from WSL2").

What that section doesn't say:

- `.cargo/config.toml` needed no `[target]` section: rustc already links this target with
  `x86_64-w64-mingw32-clang`, and links libunwind statically.
- `cargo xtask win-run <test program> <args>` is the helper cargo calls for each test program. It keeps one copy
  of each in the dev folder's `tests`, about 340 MB for the core's two.
- A program that didn't change isn't copied again, so a second `cargo xtask win` works while the first one's
  program runs. After a rebuild it stops with "couldn't be replaced. Is it running?".
- WSL sets file times on the Windows drive in whole seconds. The check for a changed program allows for it.
- In `cargo xtask win`, `--release` and `--build-only` are read only before the first word that isn't one of
  them. Everything after that goes to the dev CLI.
- The 29 s of the core's tests are the offline tests in `crates/core/src/meta/cache.rs`: their server socket is
  bound and never listens, and Windows takes 2 s to give up on each try.
- `cargo xtask win test -p prism-rust-cli` fails: those tests start the dev CLI by its path in WSL.

**Not checked:** a Windows PC other than this one, and Windows 10. The programs' import tables name only DLLs
that Windows ships.
