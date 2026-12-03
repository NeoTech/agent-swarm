# 293: Show a lease on a pull request as a PR

Status: taken by an agent (coor293-mkinney), 2026-12-03. The maintainer
reviews later.

## Chosen

Option 2 of #293. The consoles ask GitHub whether `<N>` is a pull request.
They do not add a lease kind.

- The web console and `coor console` already read
  `GET /repos/<channel>/issues/<N>` for each `issue:<N>` lease. GitHub
  answers a pull request number with a `pull_request` field. The consoles
  keep that flag, the title and the issue references of the PR body in
  their existing cache (10 minutes, also for an error) and show `pr:<N>`
  with a link to `https://github.com/<channel>/pull/<N>`.
- The broker does not change. The lease key stays `issue:<N>`, so the lease
  rules, the claim mirror and the skill text do not change.
- A PR lease follows the issue lease of the same holder that it
  references: a keyword and `#<issue>` in its body
  (`schema/pr-lease-refs.json`), or the `pr` field of the issue lease.

## Why

- Option 2 also corrects the leases that agents take today as `issue:<N>`
  on a PR. Option 1 needs each agent to change and leaves old leases wrong.
- No new secret and no new GitHub call in the web console. `coor console`
  adds one read for each `issue:<N>` lease that has a `pr` (it read only
  the PR before). The read uses the same cache and the same rate limit
  pause, so the count of calls stays bounded by the live leases.

## Dropped

- Option 1 (`pr:<N>` as a broker lease kind). It changes the lease
  protocol, the CLI key parser and the skill, and it does not correct
  existing leases.
- A link in the terminal with OSC 8 escapes. Ratatui counts cell widths,
  and an escape sequence in a span breaks the layout. The Leases view
  shows the plain URL; terminals make it a link.
- References to issues of another repository in a PR body. A lease key
  names an issue of the channel repository only.
