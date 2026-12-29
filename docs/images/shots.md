# README images

How each image was made, so the next refresh is a re-run. Take an image again when the screen it shows changes.

| File | Shows | How to reach that state | Size | Taken |
|---|---|---|---|---|
| play.webp | The Play screen with the installation Fabric builds chosen | the window as it opens | 1280×720 @2x, scaled to 1920 | 2026-12-29 |
| installations.webp | Four installations, two of them with a loader | Installations | the same, the top 500 px | 2026-12-29 |
| new-installation.webp | The form for a new installation | Installations, then New installation | the same | 2026-12-29 |
| mods.webp | The mods of Fabric builds, one switched off | Mods | the same | 2026-12-29 |
| find-mods.webp | A search for "lamp" on Modrinth | drawn by the window's tests, see below | 1280×720 @1x, the top 570 px | 2026-12-29 |
| server.webp | A new server, before Mojang's EULA is accepted | drawn by the window's tests | 1280×720 @1x, the top 500 px | 2026-12-29 |
| crash.webp | What the player reads after a game that ran out of memory | drawn by the window's tests | 1280×720 @1x, the top 500 px | 2026-12-29 |

The first four come from the real window, a development build on a virtual screen.

## The data

Nothing in the pictures is a real account, a real mod or a real world. In a scratch folder:

1. `cargo build -p prism-rust --features dev-offline -p prism-rust-cli`.
2. Set `XDG_DATA_HOME` to the scratch folder. Where Mojang's servers can't be reached, copy
   `crates/core/tests/fixtures/version_manifest_v2.json` to `prism-rust/meta/` in it: the window then uses that saved list.
3. Make the installations with `prism-rust-cli installation create <name> --version <version>`: Survival 1.21.8, Old world
   1.12.2, Fabric builds 1.21.1 with `--loader fabric --memory 4096`, Quilt test 1.20.1 with `--loader quilt`. On
   2026-12-29 the loaders' servers couldn't be reached, so the two `[[components]]` entries for Fabric 0.16.10 and Quilt
   0.27.1 were written into `installation.toml` by hand.
4. Make four small `.jar` files, each with only a `fabric.mod.json` of an invented mod (Map Pins, Paper Lamps, Quiet Rain,
   Wider Paths). Add them with `prism-rust-cli mods add`, and switch Quiet Rain off with `mods disable`.
5. `prism-rust-cli accounts add-offline Player`.

## Capture

```bash
Xvfb :77 -screen 0 2560x1440x24 &
DISPLAY=:77 SLINT_SCALE_FACTOR=2 target/debug/prism-rust --renderer software &
DISPLAY=:77 xdotool mousemove 136 264 click 1      # the sidebar's Installations
DISPLAY=:77 import -window root installations.png
ffmpeg -i installations.png -vf "crop=2560:1000:0:0,scale=1920:-1:flags=lanczos" -c:v libwebp -quality 82 installations.webp
```

Move the pointer to the top right corner before each picture, so nothing shows as hovered. Leave out the Settings screen,
which shows the launcher's version, and the Accounts screen of a machine without a password store, which shows a warning.

The other three are pictures that the window's tests draw in memory, with invented mods and an invented address:
`PRISM_RUST_SHOTS=<folder> cargo test -p prism-rust --features dev-offline` saves them as `dev-find-results.png`,
`dev-servers-page-eula.png` and `dev-crash.png`. Don't take a server's page from the real window: it shows the computer's
own network address.
