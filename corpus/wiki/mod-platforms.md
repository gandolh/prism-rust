---
summary: How the launcher talks to Modrinth (API v2 with a named User-Agent, facet search, project and version lookups, dependencies, hash lookups and updates, the environment field) and how it installs a Modrinth modpack (.mrpack index, side rules, overrides, hash checks, allowed hosts). CurseForge has its own page and mod jars and the mods folder have another. Read before building Modrinth mods, mod updates or Modrinth modpacks.
updated: 2026-12-29
---

# Mod platforms: Modrinth and the .mrpack format

Checked on 2026-12-21 against Modrinth's OpenAPI file (v2.7.0), the `.mrpack` format page, live API calls and Prism Launcher's source. CurseForge, which waits on its API key ([decisions.md](decisions.md)): [mod-platforms-curseforge.md](mod-platforms-curseforge.md). Reading mod jars, the `mods/` folder and update metadata: [mod-files.md](mod-files.md).

## Modrinth API basics

- Base URL `https://api.modrinth.com/v2`. Reads need no token.
- A uniquely identifying `User-Agent` is mandatory. Modrinth's own scale: `User-Agent: okhttp/4.9.3` is bad, `User-Agent: project_name` good, `User-Agent: github_username/project_name/1.56.0` better, the same plus a site or contact in brackets best. Ours is `PrismRust/<version>`, plus ` (+<contact>)` from the build-time variable `PRISM_RUST_UA_CONTACT`, which release builds set to the repository URL ([architecture.md](architecture.md)); no email or other personal contact goes in, and the repo commits no account name.
- Rate limit: 300 requests a minute per IP, token or not (confirmed live: `X-Ratelimit-Limit: 300`). Headers `X-Ratelimit-Remaining` and `X-Ratelimit-Reset` (seconds); over the limit expect HTTP 429 (not observed). Batch endpoints exist so that a 200-mod installation costs one request, not 200.
- A retired API version answers 410. List parameters (`ids`, `loaders`, `game_versions`, `facets`) are JSON arrays in the query string, URL-encoded, not comma lists. An empty list means none, not all: `game_versions=[]` answers no version (2026-12-29), so leave the parameter out or name every one.
- No ETag came with a search or a version list on 2026-12-29, so there is nothing to revalidate and each answer is asked for again. Core still sends an ETag back if one ever comes. Projects and versions are also kept on disk ([engineering.md](engineering.md)) and used when there is no network.

## Search

`GET /search?query=<text>&facets=<json>&index=<sort>&offset=<n>&limit=<n>`

- `facets` is an array of arrays: inner arrays OR, outer AND. Each facet is `type:value` or `type<op>value` with `!=`, `>=`, `>`, `<=`, `<`.
- Useful types: `project_type` (`mod`, `modpack`, `resourcepack`, `shader`), `categories` (loaders are categories here: `categories:fabric`), `versions` (game versions), `environment`, `open_source`.
- `index` is `relevance`, `downloads`, `follows`, `newest` or `updated`; `limit` is at most 100.
- Filtered to an installation: `[["project_type:mod"],["versions:1.20.1"],["categories:fabric","categories:quilt"]]` for a Quilt installation, since Quilt loads Fabric mods. Prism also lets a NeoForge 1.20.1 installation take Forge mods (`PackProfile::getSupportedModLoaders`); both are Prism's rules, not tested here.
- Each hit carries `project_id`, `slug`, `title`, `author`, `description`, `icon_url`, `downloads`, `versions`, `categories` and `environment`. `versions` are versions of the game, and `categories` holds the loaders among the other words, so a modpack's row needs no second request.

## Projects and versions

| Call | Use |
|---|---|
| `GET /project/{id or slug}` | One project: `project_type`, `loaders`, `game_versions`, `license`, the list of version ids |
| `GET /projects?ids=[...]` | Many projects at once |
| `GET /project/{id}/version?loaders=[...]&game_versions=[...]&include_changelog=false` | Versions for an installation (sort by `date_published` yourself) |
| `GET /version/{id}`, `GET /versions?ids=[...]` | One or many versions |
| `GET /project/{id}/dependencies` | Projects and versions that any version depends on (not filtered to one version) |

A version, trimmed (Fabric API for 1.20.1, as served on 2026-12-21; a dependency entry looks like `{"project_id": "...", "version_id": null, "dependency_type": "required"}`):

```json
{
  "id": "yrEIcolH", "project_id": "P7dR8mSH", "version_number": "0.92.13+1.20.1",
  "version_type": "release", "loaders": ["fabric"], "game_versions": ["1.20.1"],
  "environment": "client_or_server_prefers_both",
  "files": [{ "url": "https://cdn.modrinth.com/...jar", "filename": "fabric-api-0.92.13+1.20.1.jar",
              "primary": true, "size": 2137259, "hashes": { "sha1": "...", "sha512": "..." } }],
  "dependencies": []
}
```

- Install the file with `primary: true`; Prism falls back to the last file when none is primary. Verify the SHA-512 (or SHA-1) after download.
- `version_type` is `release`, `beta` or `alpha`. Order by `date_published`, never by parsing `version_number`.
- `dependency_type` is `required`, `optional`, `incompatible` or `embedded`. A `version_id` pins a version; when it is null, pick the newest version of `project_id` that fits the installation's loader and game version. Resolve required ones recursively with a visited set, install optional ones only when asked, refuse on `incompatible`, ignore `embedded`.

### How core installs a mod

`modplatform/modrinth/install.rs` makes a plan first, which downloads nothing, and then carries it out.

- The version: the newest release that fits the game version and an accepted loader, else the newest beta, else the newest alpha. The player can take any other fitting one.
- What it needs comes from that version's own `dependencies`, followed at most eight mods deep. Two versions of one project never go in: the first one chosen stays.
- What is there is found by the SHA-512 of every jar in `mods/`, in one `version_files` request. A project that is there is left alone, whatever its version, and is switched on if it was off. A jar Modrinth doesn't know counts by the mod id inside it: if a new file holds the same id, the player's own stays.
- `incompatible` with something that is there, or with something in the plan, refuses the install. With a `version_id` it speaks of that version only. The list of a mod that is already installed isn't read.
- Every file is downloaded and checked before the first one goes into `mods/`. When one can't go in, the others come out again.

## The environment field

Modrinth replaced the per-project `client_side` and `server_side` with one `environment` value (announced 2025-08-28; the old fields are still served and marked deprecated). Search hits carry it as a list, a version as a single value.

| Value | On a client | On a server |
|---|---|---|
| `client_only` | install | leave out |
| `client_only_server_optional` | install | optional |
| `singleplayer_only` | install | leave out |
| `server_only` | install (works in single player) | install |
| `dedicated_server_only` | leave out | install |
| `server_only_client_optional` | optional | install |
| `client_and_server` | install | install |
| `client_or_server`, `client_or_server_prefers_both` | install | install |
| `unknown` | install | install, and say it is unknown |

The table is our reading of the announcement; Prism uses the values only as search filters (client, server, both). It drives which mods a server gets when it is built from an installation or a pack (brief 27).

## Updates by file hash

The update path needs no stored metadata: hash the jars, ask Modrinth.

- `GET /version_file/{hash}?algorithm=sha1|sha512` gives the version a file belongs to. The default algorithm is SHA-1, so always say which one is sent.
- `POST /version_files` with `{"hashes": [...], "algorithm": "sha512"}` answers a map from hash to version, for the whole `mods/` folder in one request.
- `POST /version_files/update` with `{"hashes": [...], "algorithm": "sha512", "loaders": ["fabric"], "game_versions": ["1.20.1"], "version_types": ["release"]}` answers, per hash, the newest version that fits. That can be an older one than the file's own, when the player took a version made for another game version, so another id alone doesn't mean an update: compare `date_published` too. `POST /version_file/{hash}/update` does the same for one file.
- Files Modrinth does not know are missing from the answer map. They are local or CurseForge files; leave them alone.
- A file that belongs to a version with several files gets the version whichever of them it is.

### How core updates mods

`modplatform/modrinth/updates.rs` checks when the player asks, and never on its own.

- At most four requests for a folder: one `version_files`, then one `version_files/update` for each kind of version that is there. A mod on a release is asked about with `["release"]`, one on a beta with releases and betas, one on an alpha with all three. More follow only when a new version needs a mod that the old one didn't: core's installer looks that one up.
- Such a mod is installed first, in the same job, and switched on if it was there and off. When the update then can't go in, it comes out again. An update that needs a mod Modrinth has nothing of for the installation isn't offered, and the log says why.
- The new file is downloaded and checked, copied into `mods/` under a name no loader reads, renamed to its own, and only then is the old one deleted. When the old one can't be deleted, the new one is. A file that keeps its name is replaced by the rename alone. A mod that is off stays off.
- A new name that another file has, on or off, stops that mod's update, with both names in the message.
- Each mod is on its own: one that fails keeps its old file and stops no other. No network, a full disk, a game that runs or a cancel ends the whole job, and what went in by then stays.

## The .mrpack format

A zip with `modrinth.index.json` at its root, MIME type `application/x-modrinth-modpack+zip`.

```json
{
  "formatVersion": 1, "game": "minecraft", "versionId": "1.4.0", "name": "Example pack",
  "files": [{
    "path": "mods/example-mod-1.0.jar",
    "hashes": { "sha1": "...", "sha512": "..." },
    "env": { "client": "required", "server": "unsupported" },
    "downloads": ["https://cdn.modrinth.com/data/<project>/versions/<version>/example-mod-1.0.jar"],
    "fileSize": 690000
  }],
  "dependencies": { "minecraft": "1.20.1", "fabric-loader": "0.16.10" }
}
```

- `formatVersion` 1 and `game` `minecraft` only; refuse anything else.
- `dependencies` keys: `minecraft`, `forge`, `neoforge`, `fabric-loader`, `quilt-loader`. The format page says more may be added. Refuse a pack with an unknown key and name the key, as Prism does, rather than build a broken installation.
- `path` is relative. We refuse the whole pack for a `\`, a `:` or a control character anywhere, for an empty, `.` or `..` part, for a part that ends in a dot or a space, and for one of Windows' device names, on every system and for files of the server too; then the joined path must still be inside the target ([engineering.md](engineering.md), zip-slip). What the overrides hold follows the same rules.
- `hashes` must hold both SHA-1 and SHA-512. We check SHA-512 and the size, as Prism does the hash, and never read the SHA-1.
- `env` is optional; each side is `required`, `optional` or `unsupported`, and `server` means the dedicated server. A file with no `env` goes on both sides (Prism reads it so).
- `downloads` lists mirrors to try in order. Follow at least three redirects.
- Allowed hosts. Packs uploaded to Modrinth may only point at `cdn.modrinth.com`, `github.com`, `raw.githubusercontent.com` and `gitlab.com`; other implementations SHOULD keep their own allowed list. Prism keeps none. We check that list and ask the player before fetching from any other host (packs opened from a file can name anything).

### Installing a pack

1. Read the index and check all of it before anything downloads. The loader must be one that this build installs (`loader::support`); on Modrinth the version's own `loaders` and `game_versions` say so before its file downloads. A Forge version can start with `<minecraft>-`, which goes.
2. For a client, take every file whose `env.client` is not `unsupported`. Show the `optional` ones in a list to tick, as the format page recommends; Prism shows them unticked.
3. Download into a folder of its own, `installations/.pack-<random>/`, which the list doesn't show. Check the size and the hash.
4. Extract `overrides/` into it, then `client-overrides/` on top. Links are left out, all of it together may be 8 GiB, and no entry may unpack to more than the archive says.
5. Write `installation.toml`, then rename the folder to the installation's id. A failure or a cancel deletes it, and the next start deletes one that a crash left. Nothing of the pack is recorded: updating a pack in place is left out ([overview.md](overview.md)).

An override replaces a file and never writes into it, because a downloaded one can be the same file as in the files cache and in another installation (a hard link). For the same reason only `.jar` and `.zip` files go through that cache: the game may write into any other.

A server built from a pack uses `env.server`, then `overrides/` and `server-overrides/` (brief 27).

## Traps

1. No `User-Agent`, or a library default, risks a block for every player at once.
2. Hash lookups default to SHA-1. Sending a SHA-512 hash without `algorithm=sha512` finds nothing.
3. `/project/{id}/dependencies` mixes dependencies of every version; resolve from the chosen version's `dependencies` instead.
4. Loaders are `categories` in search but `loaders` on versions. A Quilt installation must ask for `fabric` as well.
5. Overrides can hold jars that are not in `files`, with no hashes. They are part of the pack; install them as files, never look them up.
6. Updating the mods of a modpack can break it: the pack chose versions that go together. Nothing of a pack is recorded, so the launcher can't tell which mods came from one. "Update all" says each time that updating the mods of an installation that came from a modpack can break it.
7. Modrinth's name for a pack's file can hold a `:` ("Yet Another Bingo: Ultimate-3.0.0.mrpack"). Ours is always `pack.mrpack`, in a folder of its own.

## Sources

- Modrinth API documentation, OpenAPI file v2.7.0 (`docs.modrinth.com`), sections on User-Agent, rate limits, search facets, version files.
- Modrinth's `.mrpack` format page (`support.modrinth.com`, "Modrinth Modpack format").
- Modrinth blog, 2025-08-28, on the new environment field.
- Live calls on 2026-12-21: `/search` with facets (12,181 hits for a loader and game version query), `/project/fabric-api/version`, rate-limit headers. On 2026-12-29: modpack searches (19,666 in all), the versions of `old-school-minecraft` and `parasites-reloaded`, and three packs' indexes.
- Prism Launcher source (commit 4ecd732, 2026-12-20): `launcher/modplatform/modrinth/`, `launcher/minecraft/PackProfile.cpp`, `launcher/modplatform/modrinth/ModrinthInstanceCreationTask.cpp`, `launcher/ui/pages/modplatform/OptionalModDialog.cpp`.
