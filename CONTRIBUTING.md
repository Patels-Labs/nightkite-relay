# Contributing to nightkite-relay

Thanks for helping. This is what we expect of a pull request, whether you wrote the code or an agent did. [AGENTS.md](AGENTS.md) has the technical side: building, testing and what must stay true of the relay.

## Before you start

- **Bugs and small fixes:** go ahead and open a PR. If there's an issue for it, link it.
- **A change to the wire, the limits, what's logged or how it's set up, and any large change:** open [an issue](https://github.com/Patels-Labs/nightkite-relay/issues/new) first. People host relays they don't update at once, so these are hard to take back.
- **A change you'd see in Nightkite**, such as its Relay page: that's discussed in [Nightkite](https://github.com/Patels-Labs/nightkite/blob/main/CONTRIBUTING.md#changes-to-the-interface), before its PR can be approved.
- **Security problems:** report them privately, through [Nightkite's security page](https://github.com/Patels-Labs/nightkite/security/advisories/new). Never in an issue or a PR.

## Using AI

Use whatever tools you like. But the PR is yours. You should be able to say what it does and why it's done that way, and answer review questions yourself. We don't expect you to have read every line of the diff, except where it handles bytes from a stranger: read that part. We do expect you to have used the result.

## Test it yourself

**A person has to try the change before the PR is opened.** Passing tests, or an agent saying it works, isn't enough.

- Run your relay and connect a real Mac to it, with a paired device if the change affects one. [README](README.md#is-it-working) says what you should see.
- Try it going wrong too: a bad token, the Mac going to sleep, the relay restarting with a session open.
- Run the checks in [AGENTS.md](AGENTS.md#build-and-test).
- In the PR, say what you tried and what you couldn't. “Not tested with an iPhone” is useful. Silence isn't.

## Keep it light

The relay runs on small servers and Raspberry Pis, for months at a time. **If you change how it runs, measure what it costs and put the numbers in the PR.**

- Measure a release build (`cargo build --release`). Debug builds are slower and will mislead you.
- Check CPU and memory while it's idle, while it's carrying a busy session, and with many connections open.
- Check that memory settles again once they close. A slow leak matters more here than a slow start.
- Compare before and after, and say what machine you used.

[Nightkite's commit graph](https://github.com/Patels-Labs/nightkite/pull/119) isn't about the relay, but it shows what we're after: the problem was measured, the slow part was rebuilt, and the PR has both sets of numbers.

## Commits

- **Use [Conventional Commits](https://www.conventionalcommits.org)**: `feat: …`, `fix: …`, `perf: …`, `refactor: …`, `docs: …`, `test: …`, `ci: …`, `chore: …`.
- **One piece of work per commit.** Don't put a whole PR in a single commit. A new setting might be the setting with its test, then the README and `deploy/` files. A small fix can be one commit.
- Each commit should build by itself, so a reviewer can follow them in order and `git bisect` works.
- Say what changed: `fix: close a pipe when its Mac goes away`, not `fix: updates` or `wip`. Tidy up the history before you ask for a review.

## Pull requests

**Keep each PR to one thing.** Two unrelated fixes are two PRs.

**The title is a Conventional Commit too**, because the version and changelog are written from it. Add `!` for a breaking change, and say in the description what people hosting a relay need to do.

**Write the description for the person reviewing it.** It should say:

- what changes, and why it's needed
- how it works, where the diff doesn't make that obvious
- what you tested, and what you couldn't
- anything you're unsure of, or want looked at closely
- measurements, as above

A few honest sentences are better than a page of headings. Please don't paste an agent's summary that lists the files changed, repeats the diff or calls the change “robust” and “comprehensive”. We'll ask you to rewrite it.

## Review

A PR needs passing CI and an approval to merge, and pushing new commits clears the approval. Reply to review comments, even if only to say why you disagree. We may turn down a change that works but doesn't fit, which is why it's worth asking first.

Be kind, and assume the other person means well.

## Licence

What you contribute is under this repo's licence, [MIT](LICENSE). Only send work you have the right to give, and say where any code you copied came from.
