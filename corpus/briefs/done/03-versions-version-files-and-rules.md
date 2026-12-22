# Task 03: Versions, version files and rules

**Depends on:** brief 02, in `done/`.

**Builder:** Opus: the rule engine and the merge decide which files every version gets on every platform, and a wrong call shows up as a crash on someone else's computer.

**Before you start:** run `brief-board guide`.

## Context

After brief 02 there is an HTTP client and a download engine. This brief reads Mojang's metadata: the
version manifest, version JSON, the rules that switch libraries and arguments on per platform, the
`inheritsFrom` merge loaders need later, and a cache so installed versions still start without a network.
It also records the metadata fixtures milestone 1's tests use. At the end `prism-rust-cli versions` lists
Mojang's versions with their type and whether this build can play them.

Read [launching.md](../../wiki/launching.md) (Version manifest, Version JSON, Rules, Test set, Traps),
[java-runtime.md](../../wiki/java-runtime.md) (the runtime's architecture feeds the rules),
[engineering.md](../../wiki/engineering.md) (Tests, Saved state) and [overview.md](../../wiki/overview.md)
(versions before 1.7.10 are left out).

Prism, for concepts only: `launcher/minecraft/MojangVersionFormat.cpp` (the fields a Mojang JSON carries),
`launcher/minecraft/Rule.cpp` (Prism checks the OS name only, because its meta server pre-digests the
rest; ours checks every condition), `launcher/meta/BaseEntity.cpp` (load from cache, then update),
`launcher/net/HttpMetaCache.cpp` (the ETag cache).

## Decisions

- **Platform** (`platform.rs`): `Platform { os: Os, arch: Arch }`, a `Copy` value; `Os { Windows, Linux,
  MacOs }` with rule names `windows`, `linux`, `osx`; `Arch { X86_64, X86, Aarch64 }`. `Platform::current()`
  reads `std::env::consts`; any other system or architecture is Unsupported ("Prism Rust runs on Windows,
  Linux and macOS."). No rule or argument decision uses `cfg!`; the value is passed in.
- **OS version** lives beside the platform, not in it: `os_version() -> String`, read once. Windows:
  `10.0.<build>` from the `windows-version` crate (0.101.0, MIT OR Apache-2.0, part of Microsoft's
  windows-rs; it calls `RtlGetVersion`, so our crates stay free of `unsafe`), a Windows-only dependency.
  macOS: `sw_vers -productVersion`. Linux: `/proc/sys/kernel/osrelease` (no rule tests a Linux version).
- **Rule context** (`crates/core/src/meta/rules.rs`): `RuleContext { platform, os_version, features }`. Its `platform.arch`
  is the Java runtime's architecture, not the host's (java-runtime.md: arm64 computers may run the x64
  runtime). Callers supply it: briefs 05 and 06 pass the host's, brief 07 passes the runtime's.
  `Features` maps a name to a bool; unknown names are false.
- **Evaluation** exactly as launching.md: no `rules` applies; otherwise start disallowed and let every rule
  whose conditions all match set its action, last match wins. `os.name`; `os.arch` (`x86` matches a
  32-bit x86 runtime); `os.version` as a regex through `regex-lite` 0.1.9 (MIT OR Apache-2.0, no Unicode
  tables, smaller than `regex`); `os.versionRange` compared numerically per dotted part, `min` inclusive,
  `max` exclusive. An unknown condition key makes that rule not match, with a debug log line.
- **Manifest** (`crates/core/src/meta/manifest.rs`): `VersionManifest { latest, versions: Vec<ManifestEntry { id, kind, url,
  time, release_time, sha1 }> }`, `VersionType { Release, Snapshot, OldBeta, OldAlpha, Other(String) }`.
- **Support** comes from the manifest alone, so every computer prints the same list: `ManifestEntry::support()
  -> VersionSupport`, an enum `Playable | Later | Never` (named so brief 16's `loader::Support` stays
  apart). Playable: a release or snapshot whose `releaseTime` is not older than
  17w43a's (2017-10-25T14:43:50+00:00, the first version JSON with `arguments`; checked on 2026-12-21
  against all 936 JSONs, no exception). Later: a release or snapshot older than that but not older than
  1.7.10. Never: old alpha, old beta and anything older than 1.7.10. Brief 12 turns Later into Playable in
  this one function; brief 09's picker follows it.
- **Version JSON** (`crates/core/src/meta/version.rs`): lenient serde; every field but `id`, `mainClass` and `libraries` is
  optional. `arguments { game, jvm, default-user-jvm }` as lists of `Arg::Plain(String) | Arg::Ruled { rules,
  value: One | Many }`; `minecraftArguments`; libraries with `name`, `downloads.artifact`,
  `downloads.classifiers`, `natives`, `extract`, `rules`, `url`; `downloads.client`, `assetIndex`, `assets`,
  `javaVersion`, `logging.client`, `inheritsFrom`, `type`, `releaseTime`. `is_modern()` means it has `arguments`.
- **Merge** (`crates/core/src/meta/merge.rs`): `merge(child, parent)` per launching.md: child libraries first, then the
  parent's whose `group:artifact` plus classifier is not already there; `arguments` lists parent first, then
  child; every other key the child's when set. Tested on a hand-written child shaped like a Fabric profile;
  real loader profiles arrive with brief 16.
- **Cache** (`crates/core/src/meta/cache.rs`): a generic `CachedJson` (file plus a sidecar holding ETag and Last-Modified),
  revalidated with brief 02's `get_conditional` on each load; 304 keeps the file. No network: the cached
  file wins, with a warning; no network and no cache: Offline. The manifest lives in
  `meta/version_manifest_v2.json`. Version JSONs live in `versions/<id>/<id>.json` (the official layout) and
  are used when their sha1 equals the manifest entry's, fetched and verified otherwise (Mojang republishes
  old JSONs); with no network an existing file is used as is, so installed versions start offline. Writes go
  through `fs::write_atomic` in `spawn_blocking`. Brief 06 reuses `CachedJson` for the runtime index.
- **Version ids** may hold spaces (`1.14 Pre-Release 1`); an id that is empty, `.` or `..`, or holds `/`, `\`,
  `:` or a control character is left out of the list with a warning, and refused as Corrupted only when
  asked for by id ("Mojang's version list has an entry Prism Rust can't store."); none exists today. An
  unknown id is Invalid: "Minecraft <id> isn't in Mojang's version list."
- **Fixtures:** `cargo xtask fixtures` (`xtask/src/fixtures.rs`, using core's client, so one HTTP stack)
  records all of milestone 1's metadata into `crates/core/tests/fixtures/`, so briefs 05 and 06 don't touch
  xtask while brief 04 edits it. It writes: `version_manifest_v2.json` whole (metadata only, about 283 KB
  on 2026-12-21), so every `support()` test, brief 12's included, has the real list; version
  JSONs byte for byte as served (their sha1 must match) for 1.7.10, 1.12.2, 1.13, 1.14 Pre-Release 1, 1.16.5,
  1.18.2, 1.19, 1.20.1, 1.21.1 and 26.4.1; 26.4.1's asset index trimmed to 50 objects; the Java runtime index
  whole; the runtime manifests of Linux `java-runtime-epsilon`, Linux `jre-legacy` and windows-x64
  `java-runtime-epsilon`, each trimmed to 40 `file` entries (at least one with `lzma`, one without, one
  `executable`), up to 10 `link` entries and the `directory` entries above the kept paths. Metadata only, never a
  jar or an asset. Ids are pinned, so a re-record changes contents, not names; the xtask prints which files
  changed. A trimmed file no longer matches Mojang's listed sha1: tests that need one compute it. Tests
  load fixtures with `include_str!` and `include_bytes!`, so a test binary run on Windows (brief 04)
  carries them. Snapshot tests are named `snapshot_*`, so brief 04 can skip them there (insta looks for
  its files through paths compiled in on Linux; Linux covers every `Platform` value anyway).
- **Dev CLI** `versions [--all]`: by default releases that are playable or later; `--all` lists every
  entry, including those marked not supported; one line per version,
  `<id>  <type>  <playable | later | not supported>`, on stdout; a header on stderr names the platform and
  OS version, so stdout is identical on every computer (brief 04 compares Windows with Linux). It takes the
  data lock (it writes the cache).

## Files you OWN

- `crates/core/src/platform.rs`, `crates/core/src/meta/` (`mod.rs`, `manifest.rs`, `version.rs`, `rules.rs`,
  `merge.rs`, `cache.rs`), their tests and snapshots, `crates/core/tests/fixtures/`, `crates/core/Cargo.toml`,
  the module lines in `crates/core/src/lib.rs`
- `xtask/src/fixtures.rs`, its line in `xtask/src/main.rs`, `xtask/Cargo.toml` (the dependency on core)
- `crates/cli/src/cmd/versions.rs` and its line in `crates/cli/src/main.rs`
- Root `Cargo.toml` (`[workspace.dependencies]` only), `Cargo.lock`
- `corpus/wiki/engineering.md` (crate rows for `windows-version`, `regex-lite` and `insta` if its version
  changed), `corpus/wiki/launching.md` (only to correct what the fixtures prove wrong),
  `corpus/wiki/status.md`, `corpus/log.md`

## Files you must NOT touch

Briefs 01 and 02's modules (beyond module lines), `LICENSE`, `README.md`, the other wiki pages.

## What to do

1. `platform.rs`, then `crates/core/src/meta/` per Decisions; `serde` and `serde_json` derive, `insta` as a dev-dependency.
2. `cargo xtask fixtures`, run once, the output committed.
3. The `versions` command.
4. Tests, no network:
   - Rules, table-driven from launching.md: each condition alone; `^10\.` against `10.0.19045` and `6.1.7601`;
     26.4.1's `default-user-jvm` gives ZGC on Linux, on macOS and on Windows `10.0.17134` (min inclusive) and
     the G1 set on Windows `10.0.17133`; an `x86` rule only for an x86 runtime; features, an unknown one false.
   - `insta` snapshots of which library names apply for 1.16.5 and 26.4.1 on Windows x86_64, Linux x86_64 and
     macOS aarch64 contexts.
   - Manifest parsing; `support()` at the edges: 17w43a Playable, 1.12.2 and 1.7.10 Later, 1.7.9 and b1.7.3 Never.
   - Every fixture version JSON parses; `is_modern()` true from 1.13, false for 1.12.2.
   - Merge: library dedupe by `group:artifact` plus classifier, argument order, `mainClass` from the child.
   - Cache with `wiremock` through `Endpoints::mock`: 200 then 304 keeps the file; a version JSON whose sha1
     changed in the manifest is fetched again; a failing server falls back to the cached file with a
     warning; no cache and no server is Offline; an id with `/` left out of the list with a warning and
     refused as Corrupted when asked for.

## Acceptance

- [x] `cargo xtask check` passes.
- [x] `cargo run -p prism-rust-cli -- versions` against Mojang lists the current release first as playable
      and 1.12.2 as later; `--all` shows old alpha entries as not supported. Run twice with `-v`: the second
      run logs a 304 for the manifest.
- [x] With the network cut by a dead proxy (`HTTPS_PROXY=http://127.0.0.1:9`), the same command prints the
      same list from the cache plus the warning; with the proxy and an empty `--data-dir` it exits 1 with
      the Offline sentences.
- [x] `bash corpus/lint.sh` passes.

## Outcome (2026-12-22)

Built. `cargo xtask check` passes with 116 tests, 37 of them new: 36 in core's modules and one in
`crates/cli/tests/versions.rs`, which runs the built dev CLI.

**Acceptance, against Mojang on 2026-12-22:** `versions` prints 78 lines, `26.4.1  release  playable` first and
`1.12.2  release  later` among them. The second run with `-v` logs "hasn't changed (304)". `--all` prints all
936 versions, 35 of them `old_alpha  not supported`. With the dead proxy the same 78 lines come from the saved
copy in 0.03 s, with a warning on stderr. With the proxy and an empty data folder it exits 1 after 12 s, the
retries, with the Offline sentences and nothing on stdout.

**The fixtures:** 16 files, 668,626 bytes, in `crates/core/tests/fixtures/`, written by `cargo xtask fixtures`: the
version list, ten version files, 50 objects of 26.4.1's asset index, the Java runtime index, and cut-down
manifests of `java-runtime-epsilon` (Linux, Windows) and `jre-legacy` (Linux). Recording again replaces the
version list, so no test names the newest version or the exact count.

**Also checked by hand:** 126 real version files spread over the whole list parse. For the libraries and arguments of
the ten recorded files, a separate Python evaluation of the rules agrees with this one everywhere. Mojang
answers the made-up ETag below with the whole file.

**The public API of core:**

```rust
// platform
enum Os { Windows, Linux, MacOs }                // rule_name(self) -> &'static str: windows, linux, osx
enum Arch { X86_64, X86, Aarch64 }               // rule_name(self): x86_64, x86, aarch64
struct Platform { os: Os, arch: Arch }           // Copy, Eq, Hash; Display is "windows x86_64"
Platform::current() -> Result<Platform, Error>   // Unsupported on any other system
os_version() -> String                           // read once; "" with a warning when it can't be read
// meta::rules
struct RuleContext { platform: Platform, os_version: String, features: Features }
struct Features                                  // Default: all off; Features::from([("is_demo_user", true)])
Features::get(&self, &str) -> bool
struct Rule                                      // only read from JSON
allows(&[Rule], &RuleContext) -> bool
// meta::manifest
struct VersionManifest { latest: Latest { release, snapshot }, versions: Vec<ManifestEntry>, .. }
VersionManifest::load(&Client, &DataPaths) -> Result<VersionManifest, Error>            // async
VersionManifest::find(&self, id: &str) -> Result<&ManifestEntry, Error>
struct ManifestEntry { id, kind: VersionType, url: Url, time: String, release_time: String, sha1: Hash }
ManifestEntry::support(&self) -> VersionSupport  // Playable, Later, Never
enum VersionType { Release, Snapshot, OldBeta, OldAlpha, Other(String) }                // as_str(), Display
// meta::version
struct Version { id, main_class, libraries: Vec<Library>, kind: Option<VersionType>, inherits_from: Option<String>,
    arguments: Option<Arguments>, minecraft_arguments: Option<String>, downloads: Downloads,
    asset_index: Option<AssetIndex>, assets: Option<String>, java_version: Option<JavaVersion>, logging: Logging,
    release_time: Option<String> }
Version::load(id: &str, &Client, &DataPaths) -> Result<Version, Error>                  // async
Version::is_modern(&self) -> bool
struct Arguments { game: Vec<Arg>, jvm: Vec<Arg>, default_user_jvm: Vec<Arg> }
enum Arg { Plain(String), Ruled { rules: Vec<Rule>, value: ArgValue } }
Arg::values(&self, &RuleContext) -> &[String]    // empty when the rules say no
enum ArgValue { One(String), Many(Vec<String>) }
struct Library { name, downloads: Option<LibraryDownloads>, natives: BTreeMap<String, String>, extract: Extract,
    rules: Vec<Rule>, url: Option<Url> }
Library::applies(&self, &RuleContext) -> bool
struct LibraryDownloads { artifact: Option<RemoteFile>, classifiers: BTreeMap<String, RemoteFile> }
struct Extract { exclude: Vec<String> }
struct RemoteFile { path: Option<String>, url: Option<Url>, sha1: Option<Hash>, size: Option<u64> }
struct Downloads { client: Option<RemoteFile>, server: Option<RemoteFile> }
struct AssetIndex { id, total_size: Option<u64>, file: RemoteFile }
struct JavaVersion { component: String, major_version: u32 }
struct Logging { client: Option<LogConfig { argument: String, file: LogFile { id, file: RemoteFile } }> }
// meta::merge
merge(child: Version, parent: Version) -> Version
// meta::cache
CachedJson::new(file: impl Into<PathBuf>, url: Url) -> CachedJson
CachedJson::load::<T: DeserializeOwned + Send + 'static>(&self, &Client) -> Result<T, Error>    // async
```

What the signatures don't say:

- `os_version()` is `major.minor.build` on Windows, the product version on macOS and the kernel release on Linux.
- `versions` prints `<id>  <type>  <playable | later | not supported>`, two spaces between the columns. Its first
  line on stderr is `Prism Rust on <os> <arch>, version <os version>`.
- A saved copy has a sidecar, `<name>.etag.toml`, written after it, which holds the copy's sha1. The ETag is sent only
  when that sha1 fits the main file. After a crash between the two writes, or a fall back to the `.bak`, the
  file is fetched whole.
- With a copy and no ETag for it, the request says `If-None-Match: "none"`. That makes brief 02's client try
  once, so an offline start doesn't wait for the retries.
- Any failure with a copy at hand, a 4xx included, uses the copy and logs a warning. A copy that can't be saved
  is a warning too.
- `Version::load` takes only ids in Mojang's list. A loader's own file goes through `CachedJson` and `merge`.
- `merge` compares the parent's libraries with the child's only, by `group:artifact` and classifier. It keeps
  the child's `inherits_from`.
- A rule with a condition this build doesn't know never matches. An empty `rules` list applies.
- An empty `url` reads as `None`. A `sha1` that isn't 40 hex digits fails the whole file.
- `release_time` is text. Every time in Mojang's list is UTC in one format, so text order is time order.
- `VersionManifest` has a private field; tests build one from JSON.

**Not as the brief says:** `.cargo/config.toml` got an `[env]` table for insta (see Traps). `Downloads` has `server`
as well, for brief 26. The warning about an old copy is a log line, which the dev CLI shows on stderr.
launching.md has two corrections the fixtures prove, about `versionRange` and `default-user-jvm`, and a clearer
sentence on the merge: 1.13 to 1.18.2 list LWJGL modules twice under one name.

**Not covered:** nothing ran on Windows or macOS. Their branches of `os_version()` and the Windows test wait
for brief 04 to compile them. `cargo xtask fixtures` ran once.

**Traps:** a child process started inside core's tests holds the lock file for a moment, and `lock.rs`'s test then
fails now and then. insta did that by running `cargo metadata`; `INSTA_WORKSPACE_ROOT` stops it, so
keep that table. wiremock's `with_priority` sorts the mocks again, and dropping a scoped one then removes
another. New snapshots need one run with `INSTA_UPDATE=always`. `cargo xtask` compiles core now, so while core
doesn't build, call `cargo clippy` directly.
