# A file lease can name its pull request

Status: decided. Issue: NeoTech/agent-swarm#425.

## Problem

A job that drives one PR (review and fix rounds, merge) holds
`file:pr/<N>`, so that no second agent drives the same PR. `coor lease take
file:pr/123 --pr 123` was refused. Thus the lease list and the console could
not link the lease to its PR.

## Chosen

- **`pr` on a `file:` lease.** This is the first option of the issue. The
  field is a link, as on an issue lease (`188-link-records.md`): it is
  optional, the holder can change it with a take or with `coor lease renew
  <key> --pr <n>`, and a take without it keeps it. `branch` stays on an issue
  lease only: the issue does not ask for it.
- **The same chain.** `coor lease list` adds `review_slot` and `merge_entry`
  to each lease with a link, so a linked `file:` lease gets them with no new
  code.
- **The path is a convention.** The broker does not compare `file:pr/<N>`
  with `pr`. A hot file such as `file:CHANGELOG.md` can also name the PR that
  changes it.
- **`pr` is a PR of the channel repository.** It wins over a repository in a
  key such as `file:<repo>/pr-<N>`, in the two consoles. The queue chain also
  reads `pr` as a PR of the channel. Without `pr`, such a key keeps its own
  link in the web console.
- **Console.** The key stays visible, because it is the identity of the
  lease. The web console links it to the PR. `coor console` shows
  `file:pr/<N> → pr:<N>` and the URL. The lease keeps its age colour: the
  driver still works, so this is not the "PR open" state of #410.
- **Doing column.** Not changed. A `file:` lease alone is not work
  (`263-doing-column.md`).

## Compatibility

- The change adds no column and no necessary field. An older client works as
  before.
- An older broker refuses `pr` on a `file:` lease (`400`). It also refuses to
  restore a backup that has such a lease or its messages. Update the broker
  first, and do not restore a newer backup on an older broker.

## Dropped

- **A lease family `pr:<N>`** (the second option of the issue). It needs a new
  key form in the schema, the CLI, the backup and the consoles, and older
  clients refuse it. It also looks like the `pr:<N>` label that the console
  shows for an `issue:<N>` lease on a PR. #410 dropped it too.
