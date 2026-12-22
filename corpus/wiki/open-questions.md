---
summary: Questions still open for Prism Rust as of 2026-12-21, and what each waits on. How friends outside the home network reach a local server (left for later by the owner); whether Mojang approves the Azure app and when; whether CurseForge grants a key; which toolkit the spike picks; how macOS gets tested; whether Windows builds get signed. Read before planning past milestone 5 or answering "when can it sign in".
updated: 2026-12-21
---

# Open questions

## Friends outside the home network

How should a friend somewhere else join a server running on the player's computer? Options: try UPnP
to open the port on the router and show the public address; show a short port-forwarding guide; point
to a tunnel service or mod. The owner said on 2026-12-21 to leave it for later; it waits in
`todos/blocked/friends-outside-the-network.md` for the owner's go after milestone 5. Friends on the same network need nothing.

## The Mojang approval

Mojang reviews each new Azure app before it may call the Minecraft services API. Community reports
put it at days to weeks, and a hobby project's approval isn't guaranteed. Brief 15 waits on it. If it
never comes, the launcher can't offer online play, and the offline-profile rule
([decisions.md](decisions.md)) keeps it from playing at all without an owned account.

## The CurseForge key

CurseForge approves keys for third-party launchers under its own terms. Briefs 24 and 25 wait on it.
Without it, CurseForge packs stay out and Modrinth carries the mods.

## The toolkit

Slint or iced: brief 08 decides by its stated rule. Later UI briefs describe screens by behaviour so
they hold for either.

## macOS

Nobody can run the launcher on a Mac yet. The code handles macOS where the game needs it; nothing
proves it works.

## Signing Windows builds

Unsigned builds trip SmartScreen ("Windows protected your PC"), which the player can pass. Windows 11's Smart
App Control blocks an unsigned app its cloud check doesn't know, with no exception for one app
([engineering.md](engineering.md)), so some players can't run them at all. A certificate costs money every year.
Brief 30 ships unsigned and says so in the README; signing waits for a reason.
