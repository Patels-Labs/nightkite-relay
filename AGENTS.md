# Working on nightkite-relay

A small Rust server that joins a [Nightkite](https://github.com/Patels-Labs/nightkite) Mac and its paired devices when they can't reach each other directly. [README.md](README.md) covers running it; the comment at the top of [`src/lib.rs`](src/lib.rs) describes the wire. This file is what you need to change it.

## Build and test

It builds anywhere Rust does. CI runs both of these on Linux:

```bash
cargo test --locked
docker build -t nightkite-relay .
```

`src/lib.rs` is the relay, `src/main.rs` reads the environment and runs it, and `tests/relay.rs` drives a real one over QUIC on this machine. A behaviour change gets a test there.

## What must stay true

The relay is on the open internet, run by people who trust it not to matter if it's compromised.

- **It can't read what it carries.** The Mac and the device seal everything with Noise. Never add anything that needs the contents.
- **It keeps nothing**: no disk, no database, no accounts.
- **It never logs the token** or whole keys, only addresses and a short key prefix.
- **Everything a stranger can use up has a limit**: connections, unfinished hellos (in all and per address), pipes per Mac, and time. Anything new needs one too. Treat every byte before the token is checked as hostile, and never panic on it.
- **Only a key's holder can register under it**, which the Noise XN handshake proves.

## The wire is shared

Nightkite depends on this crate directly, as the submodule `core/nightkite-relay`, and people host relays they don't update at once. A wire change needs a matching PR in Nightkite, and a new ALPN (`nightkite-relay/1`) if old and new can't talk. Mark it `!` in the title. Changing the crate's public functions can break Nightkite's build too, so try it there: check out your branch in the submodule and run `cargo test --workspace` from Nightkite's root.

## Code

- Match the file you're in. Lines run long and comments are short, saying why. **Don't run `cargo fmt`**: the code isn't formatted with it, and the diff would bury your change.
- Think twice before adding a dependency. If you do, commit `Cargo.lock`.
- Every `.rs` file starts with `// SPDX-License-Identifier: MIT`. Nightkite's build fails without it.
- If you change an environment variable, the port or a log line, update README, `Dockerfile` and `deploy/` with it.

## Pull requests

**Read [CONTRIBUTING.md](CONTRIBUTING.md) before you commit or open a PR, and follow it.** It applies to PRs you open for someone. For you, that means:

- **A person has to try the change before the PR is opened.** Tell them exactly what to run and what to look for, and wait. Never write that someone tested something unless they told you they did.
- **For a change to the wire, the limits, what's logged or how it's set up, ask whether it's been discussed.** If it hasn't been, help them write the issue before you open a PR.
- **If you change how it runs, measure a release build** and put the numbers in the PR. Never estimate them.
- **Commit as you go**, one piece of work at a time, not the whole PR at the end.
- **Write a short description for a person**: what changed, why, what was tested and what wasn't. Don't list files or retell the diff.

And for the PR itself:

- Work on a branch; `main` only takes PRs. Keep each PR to one thing.
- **The title is a [Conventional Commit](https://www.conventionalcommits.org)**, because release-please writes the version and changelog from it: `feat: …`, `fix: …`, `feat!: …` for a breaking change, and `docs`, `chore`, `ci`, `refactor` or `test` for the rest.
- Say what you ran and what you couldn't check.
- Leave the version, `CHANGELOG.md` and the release PRs alone: release-please does those.
- Never commit a token or a filled-in `relay.env`.
- Report security problems privately, through [Nightkite's security page](https://github.com/Patels-Labs/nightkite/security/advisories/new), not in a PR or an issue.
