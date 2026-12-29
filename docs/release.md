# Making a release

`cargo xtask dist` builds what a player downloads and stops there. It sends nothing anywhere: putting
the files on a download page is a step of its own.

## Once per machine

- What `cargo xtask win` needs: llvm-mingw and the Rust target, in
  [windows-builds.md](../corpus/wiki/windows-builds.md).
- `cargo install --locked cargo-about --version 0.9.3 --features cli`, which collects the licences of the libraries.

## The variables

The build reads three variables from the environment. Type them in the terminal you build in, and put
them in no file of the repo. `dist` says only whether each is set.

| Variable | Needed | What it is |
|---|---|---|
| `PRISM_RUST_MSA_CLIENT_ID` | yes | the approved Azure client ID, for the Microsoft sign-in |
| `PRISM_RUST_CURSEFORGE_API_KEY` | no | the CurseForge key; a build without it leaves CurseForge out |
| `PRISM_RUST_UA_CONTACT` | no | the repository's web address, which the services see with every request |

`read -rs` takes a value without showing it or keeping it in the shell's history:

```bash
read -rs PRISM_RUST_MSA_CLIENT_ID && export PRISM_RUST_MSA_CLIENT_ID
read -rs PRISM_RUST_CURSEFORGE_API_KEY && export PRISM_RUST_CURSEFORGE_API_KEY
export PRISM_RUST_UA_CONTACT=<the repository's web address>
```

## Build

The version is the one in the root `Cargo.toml`, under `[workspace.package]`. Raise it first, then:

```bash
cargo xtask check
cargo xtask dist              # or --windows, or --linux
```

What comes out, in `dist/`, which git ignores:

| File | What is in it |
|---|---|
| `prism-rust-<version>-windows-x64.zip` | `prism-rust.exe`, `README.txt`, `LICENSE`, `THIRD-PARTY-NOTICES.txt`, `RUST-LIBRARY-NOTICES.html` |
| `prism-rust-<version>-linux-x64.tar.gz` | the same with `prism-rust`, its menu entry (`prism-rust.desktop`) and its icon, all in one folder |
| `SHA256SUMS` | a line for each archive; `sha256sum -c SHA256SUMS` in `dist/` checks them |

`dist` refuses a program that has the development build's offline profile in it, or the path of your
home folder. It stops too when a library has a licence that `about.toml` doesn't accept, and before it
compiles anything when a toolchain lacks a licence that belongs in the archive: Rust's page about its own
library, or for Windows one of the three texts of llvm-mingw. The message names the file.

The Linux program needs a glibc at least as new as that of the system it was built on.

## Check it on Windows

1. Copy the zip to the Windows computer, best by downloading it: Windows checks downloaded files more
   strictly than copied ones.
2. Unzip it, open the file's Properties and look at the icon and, under Details, the version.
3. Open `prism-rust.exe`. The program isn't signed, so Windows can stop it in two ways:

| What Windows shows | What a player can do |
|---|---|
| SmartScreen: "Windows protected your PC" | More info, then Run anyway |
| Smart App Control: the app is blocked | nothing: Windows 11 has no exception for one app |

Only signing fixes the second. The `README.txt` in the zip tells the player about both, and doesn't
tell them to turn anything off.

## Left out for now

- An installer: the zip needs no administrator, and nothing is installed.
- The launcher updating itself: a player downloads the next version.
- Signing: it costs money or an application to a signing programme.
