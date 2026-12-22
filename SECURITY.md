# Security policy

## Reporting a problem

Please don't open a public issue for a security problem. Report it privately instead:
open https://github.com/NickSolante/prflow/security/advisories/new, or use **Report a vulnerability**
on the repository's Security tab. Only the maintainer sees the report.

Include what you found, how to reproduce it, and which release you used.

## Supported versions

Only the latest release gets fixes. prflow is a personal project and has no long-term support branches.

## What prflow can reach

So you know where the risk sits:

- **The VS Code extension** signs in to GitHub through VS Code with the `repo` scope, or uses an
  access token you give it for GitLab or GitHub Enterprise, kept in VS Code's secret storage. It
  reads pull requests, and when you ask it to, it posts comments, reviews, approvals and Viewed
  marks as you. It talks only to the host your repository's `origin` is on. It runs `git` and the
  bundled `prflow` binary in your workspace, and it changes your branch only when you choose to
  switch to a pull request's branch, after confirming.
- **The `prflow` command** reads your repository through `git` and makes no network requests of its own.
  The exception is `--scip auto`, which builds a code index with `npx --yes @sourcegraph/scip-typescript`
  (which npm may download) or `rust-analyzer`.
- **The HTML report** is a single file with your code in it. Anything that can read the file can read
  that code, so share it as you would the code itself.

Neither part sends telemetry.
