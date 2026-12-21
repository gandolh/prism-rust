# Routing profile: Prism Rust

Read by the `orchestrate` skill at the start of a work request.

## Skill choices

| Purpose | Skill |
|---|---|
| Implement | `plan-split-dispatch` |
| Capture | `corpus-flow` |
| Query knowledge | `corpus-flow` §5 |
| Settle a design before briefs | `grill-me`, one question at a time |
| Debug a failing launch or download | `diagnose` |
| Code style | rustfmt and clippy as [wiki/engineering.md](wiki/engineering.md) sets them (the estate's house-style skill is for TypeScript) |
| Review | inline (no project reviewer yet) |
| Pre-PR | none (work lands on main) |

## Intent table

| The user says | Route to |
|---|---|
| "add a todo", "note this for later" | `corpus-flow` §1 |
| "write the briefs", "promote X" | `corpus-flow` §2 |
| "let's build brief NN" | `corpus-flow` §3, then `plan-split-dispatch` |
| "what does the wiki say about X" | `corpus-flow` §5 |
| "how does launching work", "why does version X fail" | [wiki/launching.md](wiki/launching.md) |
| "how does sign-in work" | [wiki/sign-in.md](wiki/sign-in.md) |
| "Forge fails to install", "add a loader" | [wiki/mod-loaders.md](wiki/mod-loaders.md) |
| "Modrinth", "CurseForge", "modpack" | [wiki/mod-platforms.md](wiki/mod-platforms.md) |

## READ / SKIP / SKILLS

| Always READ | Always SKIP | Load SKILL |
|---|---|---|
| [index.md](index.md) | `target/` | `corpus-flow` for any capture or completion |
| [wiki/status.md](wiki/status.md) | `briefs/` and `todos/` wholesale | `plan-split-dispatch` for 3 or more independent chunks |
| [wiki/architecture.md](wiki/architecture.md) | recorded JSON fixtures, unless a test needs one | `grill-me` before a new feature |
| [wiki/decisions.md](wiki/decisions.md) | | `diagnose` for a failure with no clear cause |

## Knowledge routing

| Question shape | Layer | Why |
|---|---|---|
| "Why is it built this way?" | `wiki/` | The corpus is the why. |
| "How does Mojang, Forge or Modrinth do X?" | the matching research page, then the live source | The page says where it checked; the source wins. |
| "How does Prism do X?" | [wiki/prism-reference.md](wiki/prism-reference.md), then Prism's code | Prism is the reference, read at its own source. |
| "Where does feature Y live?" | `grep` | Structural. Never ask the wiki. |
| "Did I get every usage?" | `grep -rnw` | Completeness needs exhaustive search. |
| "Does it do what the brief says?" | the tests and a real launch | Behaviour is verified, not remembered. |

**Code graph:** not installed; there is no code yet. Revisit once the code passes a few thousand lines.
