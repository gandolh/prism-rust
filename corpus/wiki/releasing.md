---
summary: How a Prism Rust release is made and what is in it. cargo xtask dist with its two archives and its checks (the client ID, no development build, no home folder path), the third-party notices, the release profile, the Windows resources, the glibc a Linux build needs, how packaging could grow (installer, deb, Flatpak, macOS) and what SmartScreen and Smart App Control do to an unsigned app. Read before a brief that touches packaging, the release build or signing.
updated: 2026-12-29
---

# Releases

There is no CI: a release is built on one machine with `cargo xtask dist`, and
[docs/release.md](../../docs/release.md) has the steps for the person who makes one.

## What `cargo xtask dist` does

- It asks for `PRISM_RUST_MSA_CLIENT_ID` before it compiles anything, says "set" or "not set" for the three variables and never shows a value. It takes `--windows` or `--linux` and refuses features.
- It builds the app alone for each target, runs `cargo about` for that target, and writes `dist/prism-rust-<version>-windows-x64.zip`, `dist/prism-rust-<version>-linux-x64.tar.gz` and `dist/SHA256SUMS`. Every file in an archive has the date 1980-01-01, and the `tar.gz` names no owner.
- It refuses a program with `DEV_OFFLINE_MARKER` in it. Only code under `dev-offline` holds those words, and the app logs them at its start, so the linker keeps them. Other words prove nothing: a `.slint` file compiles into every build.
- It refuses a program with the builder's home folder in it. A panic names its source file, and a plain release build held that folder's path over 650 times (2026-12-28), user name included. `dist` therefore builds with `--remap-path-prefix`, which writes `~` instead. Cargo's own `trim-paths` isn't stable in 1.100.1. `cargo xtask win --release` doesn't do this: its programs aren't for giving away.
- Third-party notices: `about.toml` accepts what `deny.toml` allows, in the same order, and a test keeps the two lists equal. MIT and Apache require the texts in a binary release. The font's licence is added by hand, since cargo knows only crates. So is what the toolchains link in, read from the ones that build the program, so a new pin brings its own texts: Rust's page about its library goes into both archives as `RUST-LIBRARY-NOTICES.html` (1.5 MB), and the Windows notices end with the mingw-w64 runtime, winpthreads, and LLVM's compiler-rt and libunwind. The Linux notices don't name those: glibc and `libgcc_s` are the player's own. A missing or empty text stops `dist` before it compiles. `cargo test -p xtask -- --ignored --nocapture real_papers` lists all of it without a release build.

## Windows resources

`crates/app/build.rs` compiles `crates/app/windows/prism-rust.rc` with `embed-resource` for every Windows build: the icon, the version that Properties shows, and the manifest (UTF-8 code page, long paths, sharp text on every screen, Common-Controls 6, no administrator, Windows 10 and 11). A missing `windres` fails the build. The icon is drawn by `cargo xtask icon`; both its files are committed.

## Release profile

```toml
[profile.release]
lto = "fat"
codegen-units = 1
strip = "symbols"
panic = "unwind"   # a panicking job fails; the launcher stays up
[profile.dev.package."*"]
opt-level = 2      # dependencies optimized: software rendering and hashing stay usable in debug
```

- Keep `opt-level = 3`, because the software renderer is CPU-bound. Try `"s"` per package only where `cargo bloat --release --crates` shows a large crate that isn't on a hot path.
- Allocator: start with the system one. glibc's per-thread arenas can hold memory after a big download, so RSS stays high; measure first, then try `malloc_trim(0)` after large jobs or `mimalloc` 0.1.52.

## What each system gets

- Windows: a portable zip. No admin rights needed, which school and shared PCs require. An installer can come later with NSIS (`makensis` runs on Linux) or Inno Setup on Windows. cargo-packager lists NSIS and WiX, but not whether it builds them on Linux.
- Linux: a `tar.gz` with the program, a `.desktop` file and an icon. The one built on 2026-12-28 needs glibc 2.35 (Ubuntu 22.04, Debian 12 and newer) and nothing else but `libm` and `libgcc_s`. Later: `.deb` through `cargo-deb` 3.8.0, AppImage and Flatpak (their runtime needs on current distros unverified). For an old glibc, `cargo zigbuild --target x86_64-unknown-linux-gnu.2.28` (0.25.1); whether aws-lc-sys and Slint build under it is unverified. Not musl: winit loads X11 and Wayland libraries with dlopen.
- macOS, best-effort: build on a borrowed Mac. Players allow the unsigned app under Privacy & Security.

## What Windows does to an unsigned app

- **SmartScreen.** Unsigned downloads get "Windows protected your PC", and reputation restarts each release. For now the README in the zip says "More info, Run anyway".
- **Smart App Control** (Windows 11) is stricter: if its cloud check can't vouch for an app and it is unsigned, it is blocked, and "there is currently no way to bypass Smart App Control protection for individual apps" ([Microsoft's FAQ](https://support.microsoft.com/en-us/windows/security/threat-malware-protection/smart-app-control-frequently-asked-questions), read 2026-12-22).
- **Signing** is the only way past both, and isn't decided. Microsoft Artifact Signing's Basic tier includes 5,000 signatures a month; its price didn't render on Microsoft's page (third parties say US$9.99), and Microsoft Q&A answers (unverified) say individuals qualify only in the USA and Canada. SignPath's free OSS program promises "a valid, automated build" from the repo, which no-CI likely rules out.

## Sources

- Artifact Signing eligibility https://learn.microsoft.com/en-us/answers/questions/5810735/cant-create-a-new-trusted-signing-individual-ident ; pricing https://azure.microsoft.com/en-us/pricing/details/artifact-signing/
- SignPath Foundation terms https://signpath.org/terms
