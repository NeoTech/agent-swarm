# The latest release without the limited GitHub API

Status: decided by the worker of #454. The maintainer can change it.

## Problem

`coor self-update` with no broker URL, `scripts/install.sh latest` and
`scripts/install.ps1` read the tag from
`GET https://api.github.com/repos/NeoTech/agent-swarm/releases/latest`.
Without a token, GitHub permits 60 requests each hour for each IP address.
A host with many agents uses up the limit. Then the route answers `403`
with `x-ratelimit-remaining: 0`. `coor self-update` showed this as
`connection failed: cannot read the latest GitHub release`, with no status
and no reset time. The line `no broker settings (...)` before it looked
like an error, but the command continued.

## Chosen

- **The release page first.** `https://github.com/NeoTech/agent-swarm/releases/latest`
  answers `302` with `Location: .../releases/tag/vX.Y.Z`. This route is not
  part of the API rate limit. The CLI (`cli/src/release_latest.rs`) and both
  installers request it with no redirect follow and read the tag from
  `Location`. The tag must have the strict `vX.Y.Z` form, and the location
  must be in this repository. Each other answer gives a note on stderr.
- **The API route second.** When the release page gives no tag (no
  redirect, a different location, a bad tag or no connection), the CLI and
  the installers ask the API route as before. A `404` there still starts
  the source build of `install.sh`.
- **A rate limit has its own message.** A `429`, or a `403` with
  `x-ratelimit-remaining: 0` or a `retry-after`, gives:
  `the GitHub API rate limit is reached (HTTP 403, ...); it resets at
  <UTC time> (in N min). Use --to vX.Y.Z to select a release now`.
  The reset time is `x-ratelimit-reset`, else now plus `retry-after`, else
  "unknown". These are the headers that `cli/src/console/github.rs` and
  `cli/src/runner/github.rs` already read. The installers give the same text and name both
  `install.sh vX.Y.Z` (or `install.ps1 -Tag vX.Y.Z`) and
  `coor self-update --to vX.Y.Z`.
- **A new error kind, `Service`.** An error answer of GitHub is not a
  connection failure, so the CLI does not use `Transport` (which prints
  `connection failed:`). `Service` prints only its text, exits with 1 and
  counts as transient. A true connection failure to both sources stays
  `connection failed: ...` and also names `--to vX.Y.Z`.
- **Notes say `note:`.** Each information line of `coor self-update` now
  starts with `coor self-update: note:`. An error line has no `note:`. The
  line for no broker URL says `no broker URL is set (worker_url in
  config.toml or COOR_WORKER_URL); an update does not need a broker`.
- **Tests with recorded answers.** `cli/src/release_latest_tests.rs` holds
  the `302`, the `403` rate limit answer, a `429`, a `403` with requests
  left, a `200` and a `404`, in the form that the issue records. It replays
  them in memory and over a loopback socket (the real `ureq` request).
  On Windows, the same answers go to the `Get-LatestTag` function of
  `install.ps1`. `scripts/install.test.mjs` replays them to `install.sh`.

## Dropped

- **A GitHub token for the API route.** A token raises the limit, but the
  installers run before any login, and a token in an installer is a leak
  risk (AGENTS.md, "No secret in the log").
- **Follow the redirect and read the tag page.** The `Location` header is
  enough. A page body is larger and its format can change.
- **The Atom feed (`/releases.atom`).** It lists releases, but it also
  lists a prerelease, so the client must sort them. The redirect gives
  exactly the release that GitHub marks as the latest.
- **The broker (`worker/src/latest_release.ts`).** The broker also reads the
  API route, but it keeps the answer in a cache, and the issue names only
  `coor self-update` and the install scripts.
