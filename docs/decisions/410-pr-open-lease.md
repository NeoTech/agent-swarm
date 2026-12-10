# An issue lease with a linked PR shows "PR open"; the bridge part waits

Status: proposed. Issue: #410. First part only.

## Chosen

- The console shows an `issue:<N>` lease that has a linked PR (`pr` field)
  as "PR open" and gives it no amber or red age. The held age stays in the
  tooltip. A lease with no link keeps its age warning.
- The skill rule: link the PR, release the lease when the PR opens, take it
  again for the next PR of the same issue.

## Not done, and why

The issue asks the bridge to release or convert a lease of a `coor` agent.
The design of #202 (`docs/decisions/202-github-bridge.md`) says the bridge
can never take, renew or end the lease of a `coor` agent. A change needs a
new bridge operation and a wider `bridge` role. That changes auth, so the
maintainer decides. See the `ASK:` comment on #410.

## Dropped

- A new `pr:<N>` lease key family: a new protocol for a display change.
