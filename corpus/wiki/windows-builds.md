---
summary: How Prism Rust is built for Windows from WSL2 and run there. The llvm-mingw route (target x86_64-pc-windows-gnullvm) with its once-per-machine setup and checksum, cargo xtask win and win test with their limits, the DLLs a player has, times and sizes measured 2026-12-22, and the application manifest. Read before a brief that runs something on Windows or adds a crate with C or C++ in it.
updated: 2026-12-28
---

# Windows builds from WSL2

| | llvm-mingw in WSL, `x86_64-pc-windows-gnullvm` | Microsoft's files in WSL (`cargo-xwin`), `x86_64-pc-windows-msvc` | On Windows, `x86_64-pc-windows-gnu` |
|---|---|---|---|
| Needs | one tarball and a Rust target; no sudo, nothing installed on Windows | Microsoft's CRT and SDK, under a licence the owner rejected | rustup and llvm-mingw's zip on Windows |
| Result | works since 2026-12-22, at the first try. UCRT, DWARF symbols that WinDbg can't read. aws-lc-rs builds as it is, with llvm-mingw's clang and the NASM objects aws-lc-sys carries (rustls turns that feature on): no NASM, CMake or variable | never tried ([decisions.md](decisions.md)) | never needed, never tried |

- **Recommended, and what "the route in brief 04" means:** llvm-mingw 20261215 through `cargo xtask win`. Once per machine: `llvm-mingw-20261215-ucrt-ubuntu-22.04-x86_64.tar.xz` from the mstorsjo/llvm-mingw releases on GitHub, SHA-256 `7f4e94c4c3a22644d55d161c15c3c0cb4aae2373a83af87e460bb8c0af7058be`, unpacked in `~/.local/share/llvm-mingw/` (621 MB; `PRISM_RUST_LLVM_MINGW` names another folder); then, in the repo, `rustup target add x86_64-pc-windows-gnullvm`. xtask puts its `bin` on `PATH` for cargo alone.
- `cargo xtask win [--release] [--build-only] <args>` builds both programs, copies them with a `portable.txt` to `%LOCALAPPDATA%\PrismRustDev` (`PRISM_RUST_WIN_DIR`, a path as WSL sees it, names another folder) and runs the dev CLI there. Its exit code and output come through; Windows lines end in `\r\n`. Paths among `<args>` are Windows paths. A variable set in WSL reaches the build, not the program on Windows, unless `WSLENV` names it.
- `cargo xtask win test [-p <package>] [<name>] [-- <test options>]` runs tests on Windows, the core's by default. It skips `snapshot_` tests, because insta looks for its files by their path in WSL; the tests in `crates/cli/tests/` can't run there for the same reason. The core's take 29 s against 1 s on Linux: the offline tests connect to a local port that is taken but not listened on, and there each try takes 2 s to fail.
- **The programs need only DLLs that Windows 10 and newer ship.** rustc 1.100.1 links llvm-mingw's libunwind statically for this target. A crate with C++ in it could bring `libc++.dll`: after adding one, run `llvm-readobj --coff-imports <exe>` (in llvm-mingw's `bin`) and look for `libc++.dll`, `libunwind.dll` or `libwinpthread-1.dll`, which a player doesn't have. Whether each toolkit builds this way is unverified; the spike records it. Slint's Skia renderer is out: its docs require MSVC 2022.
- Measured 2026-12-22, `CARGO_BUILD_JOBS=8` on a busy machine: debug 2 min 56 s from nothing, 7 s after a change in core; release 1 min 54 s and 38 s. `prism-rust-cli.exe` is 161,888,256 bytes in debug and 5,737,984 in release; `prism-rust.exe`, still an empty `main`, 4,425,728 and 273,408. Measure from the dev folder on the Windows drive, not from the WSL share.
- `crates/app/build.rs` puts the icon, the version and the application manifest into every Windows build of the app: [releasing.md](releasing.md).
