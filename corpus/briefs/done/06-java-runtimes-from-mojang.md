# Task 06: Java runtimes from Mojang

**Depends on:** brief 03, in `done/`.

**Builder:** Sonnet: java-runtime.md pins the format down, and the engine and the metadata cache already exist.

**Before you start:** run `brief-board guide`.

## Context

The game runs only on Mojang's own Java runtimes ([decisions.md](../../wiki/decisions.md)), and since brief
03 a version JSON names its runtime component. This brief reads Mojang's runtime index, picks the platform
with java-runtime.md's fallback, installs the runtime (files, folders, links, executable bits, LZMA-packed
entries) and finds the java binary. At the end `prism-rust-cli java 26.4.1` installs Java 25 and prints its
path. This brief and brief 05 both work in core: one after the other, not side by side.

Read [java-runtime.md](../../wiki/java-runtime.md) (all of it) and [engineering.md](../../wiki/engineering.md)
(Download engine; the traps on runtime links and modes, console windows and blocking the runtime).

Prism, for concepts only: `launcher/java/download/ManifestDownloadTask.cpp` (the manifest, links,
executable bits; Prism takes raw files only), `launcher/java/download/SymlinkTask.cpp`,
`launcher/minecraft/launch/AutoInstallJava.cpp` (installing Java as part of a launch). Prism's platform
names in `launcher/SysInfo.cpp` belong to its meta server, not to Mojang: don't copy them.

## Decisions

- **Component:** `javaVersion.component` from the merged version JSON; missing means `jre-legacy`. An opaque
  key; `minecraft-java-exe` is never a runtime.
- **Index** (`crates/core/src/java/index.rs`): the URL java-runtime.md gives, through brief 03's `CachedJson` (ETag, offline
  fallback), stored as `meta/java-runtime-index.json`. `platform_key(host)` per java-runtime.md's table.
  `choose(index, component, host) -> RuntimeChoice { component, platform_key, runtime_platform, manifest {
  url, sha1, size }, version_name }` takes the first entry. On `mac-os-arm64` or `windows-arm64` a missing or
  empty list falls back to `mac-os` or `windows-x64`, with `runtime_platform.arch = X86_64`; any other gap is
  Unsupported. Unknown platform keys (`gamecore`) are skipped; `availability` is ignored.
  `runtime_platform` is what brief 07 puts into the rule context, so natives match the runtime.
- **Manifest** (`crates/core/src/java/manifest.rs`): `File { path, executable, raw, lzma: Option<_> }`, `Directory { path }`,
  `Link { path, target }`. Every path must be relative with no `..` and no root; a link's target, joined to
  the link's own folder, must stay inside the runtime folder. A manifest breaking either is Corrupted.
- **LZMA, yes.** Measured on 2026-12-21 from the manifests: Linux `jre-legacy` is 235 MB raw and 63 MB with
  LZMA, Linux `java-runtime-epsilon` 116 MB against 82, windows-x64 `jre-legacy` 150 against 45; slow
  connections are the player this launcher is for. Decode with `lzma-rust2` 0.27.0 (Apache-2.0, pure Rust,
  released 2026-12-20), `default-features = false, features = ["std"]` (no encoder, and none of its
  `unsafe` optimizations), through `LzmaReader::new_mem_limit(reader, 65_536, None)` (64 MiB), which reads
  the "LZMA alone" header with its unknown-size marker. Decoding runs in `spawn_blocking`, hashing the
  decoded bytes, which must match `raw.sha1` and `raw.size`. A file whose LZMA fails to decode or to match is
  fetched raw instead, with a warning. Tests may turn on the `encoder` feature as a dev-dependency.
- **Layout:** files in `runtimes/<component>/<platform key>/`; a marker `runtimes/<component>/<platform
  key>.toml` (`format_version`, `manifest_sha1`, `version_name`) written last with `fs::write_atomic`. A
  runtime is ready when the marker's `manifest_sha1` equals the index entry's and the java binary exists;
  launches never rehash it.
- **Install** goes into `<platform key>.new/` beside the final folder. Packed bodies go through the engine
  into `.lzma/` inside it (checked against the `lzma` sha1 and size), are decoded into place and deleted; raw
  files go through the engine straight to their place. Then directories, then links (Unix: a symlink;
  Windows: a copy of the target, java-runtime.md), then mode 0755 on executable files (Unix), then
  `<platform key>.new.toml` (the marker's fields), which says `.new/` is whole. A cancelled install leaves
  `.new/` holding only whole, verified files, so the next try resumes; nothing truncated anywhere.
- **The swap:** the current folder, if any, is renamed to `<platform key>.old` (`fs::rename_retry`), `.new/`
  takes its place, the marker is written, `.new.toml` and the old folder are deleted (a failed delete is
  retried by the next install). On Linux the rename works while a game or a server uses the runtime. On
  Windows it fails while a running Java holds the folder (FileInUse or NoPermission after the retries):
  then nothing moves, `ensure` returns the current runtime, logs the reason, and sends the warning "A
  newer Java was downloaded. It replaces the current one next time, once no game or server is using
  it."; the next `ensure` finds `.new.toml` matching the index and finishes the swap without a download.
  If the second rename fails after the first worked, `.old` is renamed back.
- **Java binary:** `java_executable(runtime_dir, os)`: Windows `<runtime>/bin/javaw.exe` (no console window,
  output still pipes), Linux `<runtime>/bin/java`, macOS `<runtime>/jre.bundle/Contents/Home/bin/java`.
- **Entry point:** `java::ensure(version, host, paths, client, job_ctx) -> Result<JavaRuntime { dir, java,
  choice }, Error>`, reporting `Stage::DownloadingJava`. Ready means it returns at once; offline, a marker
  with an existing binary is trusted.
- **Plain words:** a missing runtime is Unsupported with "Minecraft <id> can't run on this computer:
  Mojang doesn't publish the Java it needs for <system>." where `<system>` is "Linux on ARM", "32-bit
  Windows" or "32-bit Linux". Download failures use brief 01's sentences.
- **Dev CLI** `java <version> [--repair]`: loads the version, takes the data lock, ensures the runtime,
  prints "Java <version name> (<component>, <platform key>) is at <path>". `--repair` checks the installed
  folder in place with Full verify (every file rehashed, damaged or missing ones fetched again), redoes the
  links and modes and rewrites the marker, even when the marker says ready.

## Files you OWN

- `crates/core/src/java/` (`mod.rs`, `index.rs`, `manifest.rs`, `install.rs`), their tests, `crates/core/Cargo.toml`,
  the module line in `crates/core/src/lib.rs`
- `crates/cli/src/cmd/java.rs` and its line in `crates/cli/src/main.rs`
- Root `Cargo.toml` (`[workspace.dependencies]` only), `Cargo.lock`
- `corpus/wiki/engineering.md` (a crate row for `lzma-rust2` with its reason), `corpus/wiki/java-runtime.md`
  (the LZMA call and the layout as built; corrections), `corpus/wiki/status.md`, `corpus/log.md`

## Files you must NOT touch

`crates/core/src/meta/`, `crates/core/src/net/`, `crates/core/src/task.rs`, `crates/core/src/install/` (brief
05), `crates/core/src/launch/` (brief 07), `xtask/` (fixtures are brief 03's), `LICENSE`, `README.md`.

## What to do

1. `crates/core/src/java/` per Decisions; the `java` command.
2. Tests, no network:
   - `choose` on the fixture index for every row of java-runtime.md's gaps table: Linux aarch64 is
     Unsupported; macOS aarch64 with `jre-legacy` gets `mac-os` and an x86_64 `runtime_platform`; Windows
     aarch64 with `java-runtime-delta` keeps `windows-arm64`; 32-bit Windows with `java-runtime-epsilon` is
     Unsupported; a version without `javaVersion` gets `jre-legacy`.
   - The three trimmed fixture manifests parse; a `../x` path and a link escaping the folder are refused.
   - Install through `Endpoints::mock` from a synthetic manifest: a raw file, an LZMA file (packed in the
     test), a directory, a link and an executable file. Afterwards every file hashes right, the link points
     at its target (Unix), the mode is 0755, the marker exists and `.new/`, `.new.toml` and `.old/` are gone; a second
     `ensure` makes no request; a damaged LZMA body falls back to raw; a cancel mid-install leaves no
     truncated file.
   - The swap, with the rename injected: a newer manifest whose first rename fails with FileInUse returns
     the current runtime and the warning and keeps `.new/`; the next `ensure` swaps with no request.
   - A live `#[ignore]` test, `live_java_runtimes` (Linux): installs `java-runtime-epsilon` and `jre-legacy`
     into a temp data folder, rehashes every file against the manifest's `raw` sha1 in a separate pass,
     checks every link resolves, and runs each `java -version` (exit 0; the output names 25 and 1.8).

## Acceptance

- [x] `cargo xtask check` passes.
- [x] `cargo test -p prism-rust-core -- --ignored live_java_runtimes` passes against Mojang; the outcome notes
      the MB downloaded for each runtime against its raw total.
- [x] `cargo run --release -p prism-rust-cli -- java 26.4.1` prints a path, and running that binary with
      `-version` prints Java 25; the same for `1.16.5` and Java 1.8.
- [x] `bash corpus/lint.sh` passes.

## Outcome (2026-12-22)

Built. `cargo xtask check` passes with 149 tests, 12 of them new, all in core's `java`.

**Against Mojang on 2026-12-22:** `live_java_runtimes` passed. `java-runtime-epsilon` 25.0.5.1-1: 148 files and
205 links, 82 MB downloaded for 116 MB of files, 10 s. `jre-legacy` 8u202: 300 files and 3 links, 63 MB for
235 MB, 15 s. `cargo run --release -- --data-dir <folder> java 26.4.1` and `java 1.16.5` printed paths whose
`-version` says 25.0.5.1 and 1.8.0_202. On Windows `cargo xtask win --release java 26.4.1` installed
`windows-x64` (411 files, no links, 81 MB downloaded for 106 MB) in 12 s, under
`%LOCALAPPDATA%\PrismRustDev`, and its `java.exe -version` ran. `cargo xtask win test -p prism-rust-core`
passed, the real open-file swap included.

**The public API of core (`java`):**

```rust
ensure(&Version, host: Platform, &DataPaths, &Client, &JobContext) -> Result<JavaRuntime, Error>  // async
repair(..the same..) -> Result<JavaRuntime, Error>                                               // async
java_executable(runtime_dir: &Path, os: Os) -> PathBuf
struct JavaRuntime { dir: PathBuf, java: PathBuf, choice: RuntimeChoice }
index::load(&Client, &DataPaths) -> Result<RuntimeIndex, Error>                                   // async
index::platform_key(Platform) -> Option<&'static str>
index::choose(&RuntimeIndex, component: &str, host: Platform) -> Result<Option<RuntimeChoice>, Error>
struct RuntimeChoice { component: String, platform_key: &'static str, runtime_platform: Platform,
    manifest: ManifestRef { url: Url, sha1: Hash, size: u64 }, version_name: String }
manifest::parse(&[u8]) -> Result<Manifest, Error>
struct Manifest { files: Vec<File>, directories: Vec<Directory>, links: Vec<Link> }
```

- `ensure` and `repair` take no data lock: the caller does. `host` is this computer; `choice.runtime_platform`
  is what goes into the rule context at launch. `java` is `javaw.exe` on Windows.
- A ready runtime costs one request, the index asked whether it changed.
- With no network the installed runtime is returned, also when the saved index lists a newer one. That takes
  the engine's retries, about 11 s.

**Not as the brief says:** `choose` returns `Result<Option<_>>`, `None` being Unsupported, because the
sentence needs the version's id, which `choose` doesn't get. "A second `ensure` makes no request" holds for
the manifest and the files: the index is revalidated, as `CachedJson` always does. `ensure` loads the index
through `Handle::block_on` on a blocking thread: the client's retry keeps a `&dyn Error` across its sleep
(`crates/core/src/net/client.rs`), so the future of `CachedJson::load` isn't `Send`, and `net/` wasn't this
brief's. A link whose way passes through another link, and a file under a link, are Corrupted too.

**Not covered:** macOS. No manifest that Windows was offered has a link, so copying a link's target ran only
on the tests' own runtimes.

**Traps:** `VersionManifest::load`, `Version::load` and `index::load` can't be awaited inside `spawn_job`
until the client's retry drops that reference before sleeping.
