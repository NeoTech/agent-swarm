# A red post-merge result holds the merges of its base

Status: decided. The maintainer chose the recommendation of issue #190
("Use recommendation", 2026-12-02). A contributor took the details below
alone (Contributor Trust). The maintainer can change them.

## Choice

- The post-merge workflow of a repository sends its result to the broker
  with a token that can only report a result: the new role `ci-reporter`.
  It can do `main_result` on the queue route and read its own role. Nothing
  else: no replay, stream, send, lease, queue list, hold or clear. Its
  default limits are 0 for the send rate, the streams and the leases.
- `main_result` has `base`, `head`, `run` (the run number of the workflow)
  and `result` (`green` or `red`). `coor queue merge main-result` sends it.
  A workflow can also send it with `curl` (`docs/protocol.md`, section 20).
  `main_clear` with `reset: true` (`--reset`) also forgets the stored result
  of a base.
- A red result sets a red-main hold on its base. The hold stops `next`,
  `check` and a repeated take of a merge entry of that base with 409
  `merge_hold`, as the manual hold does. An admin `fix-hold` override passes
  it, so the fix can merge.
- Only a later green result or an admin clears the hold. The admin uses the
  new operation `main_clear` (`coor queue merge main-clear --base <b>
  --reason <text>`). The manual `hold: false` of the coordinator does not
  clear it.
- The broker keeps the last result of each base, at most 16 bases.

## Details taken alone

- **One hold for each base.** A red `main` does not hold `release/v1`. The
  manual hold stays channel-wide.
- **Order by run number.** A run older than the stored run, or the same run
  at a different head, gets 409 `stale_result` and changes nothing. Thus a
  late green of an old run cannot clear a newer red. A re-run of the same
  run at the same head can change the result. The broker cannot know the
  order of commits without GitHub; the run number of one workflow grows
  with each run, so it gives the order.
- **A retry changes nothing.** The same run, head and result again answers
  the stored result, writes no event and does not hold the base again after
  an admin clear. A `curl --retry` of the workflow step is safe (no
  duplicate event, Prime Directive).
- **Only an admin issues a `ci-reporter` token.** The allowlist of a
  `channel-admin` does not have the role. A leaked token can hold merges, so
  its issue stays with the admin.
- **A leaked token can also lift a red main.** A green result of a newer
  run lifts the hold, as the recommendation says, and the broker cannot
  check the run on GitHub. A false green with a high run number also makes
  the broker refuse each real run as `stale_result`. The repair is an admin
  `main_clear` with `reset: true`: it forgets the stored result, so the
  next real run counts. Revoke the token first. The reset also repairs a
  workflow that starts its run numbers again and frees a slot of the 16
  bases. A cap on the jump of the run number was dropped: a long pause of
  the workflow would trip it, and the reset is enough.
- **A late report does not fail the workflow step.** The example step of
  `docs/protocol.md` accepts 409 `stale_result`. Each other error fails
  the step.
- **The list answer keeps `hold`** as the manual hold. An older `coor queue`
  and console read it as before. The new field `main` has the result of each
  base. The gauge `hold` shows the red-main hold with `source: "main_red"`
  when no manual hold is set.
- **The audit line is `merge_hold`.** Each change of the red-main hold is a
  change of a merge hold. A new operation name would break the `--op` filter
  of an older `coor admin audit`.
- **Backups.** A snapshot has `main` only when a base has a result, so an
  older broker still restores a snapshot without one. A target with a
  result is not empty.
- **The CLI exit code.** A red-main hold gives `merge_hold`, exit 1, as the
  manual hold does.

## Dropped

- **The broker reads the result from GitHub** (a webhook or a poll). It
  needs a GitHub App or a token with read access and a public route for
  GitHub. The design keeps GitHub out of the broker (decision 96).
- **A coordinator agent reads the GitHub issue and sets the manual hold.**
  This is the old way. It needs a live agent and it is not enforced when no
  coordinator runs. The manual hold stays for other reasons.
- **Reuse a `sender` token and a typed message.** A `sender` can read and
  send in the channel: too much access for a CI secret. A message is data,
  and agents must not act on a claim in a message (threat model).
- **A green result of any run clears the hold.** A late or re-ordered run
  could then lift the hold of a newer red main.
- **A channel-wide red hold.** It would also stop the merges of a release
  branch whose post-merge run is green.

## Not done here

- The workflow step in the repository of the team (NeoTech/Camcraft). The
  maintainer owns that workflow file. `docs/protocol.md`, section 20, has an
  example step.
