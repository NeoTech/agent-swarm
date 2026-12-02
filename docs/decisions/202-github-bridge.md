# A CLI bridge with a narrow `bridge` role mirrors GitHub-only claims

Status: proposed - waits for the maintainer. Issue: #202. Taken alone under
the Autonomous Work Law and Contributor Trust.

## Chosen

- **Where it runs: a CLI command.** `coor bridge github --repo <owner/repo>
  [--once] [--dry-run] [--interval <seconds>] [--skip-login <login>]`. It
  runs on a server of the team: as a loop (a pass every 300 seconds by
  default, 60 to 600), or with `--once` from cron. It reads GitHub through
  the GitHub CLI as a child process, as `coor next` and `coor queue merge
  audit` do. The broker gets no GitHub token and makes no new GitHub call.
- **Which tokens.** GitHub: the login of `gh` on that server. Read access to
  issues, comments, PRs and the forks of the claimants is enough. The bridge
  writes nothing to GitHub. `coor`: a token with the new role `bridge`
  (`coor token issue <agent> --role bridge`). The role can use the new
  route `POST .../bridge/leases`, the lease list and the identity route.
  Nothing else: no send, no replay, no stream, no lease of its own agent, no
  `coor next`, no queue, no presence, no audit, no tokens (HTTP 403).
- **The holder is `github:<login>`.** The bridge request names the holder.
  The broker accepts only `github:` and a lower-case GitHub login. No token
  can have that name, because an agent id has no `:`. Thus the bridge can
  never take, renew or end the lease of a `coor` agent, and a `coor` agent
  can never hold a `github:` lease. The lease is a normal `issue:<N>` lease
  with the kind `work`: a `coor` agent that takes the issue gets the usual
  `409 lease_held`, and `coor next` skips the issue. A coordinator or an
  admin can still release it with a reason, as each lease.
- **The claim rules are those of `coor next`.** The bridge uses the
  `[claims]` table of `schema/pick-order.toml` (the rule "A claim must be
  live" of NeoTech/Camcraft AGENTS.md). A claim is a comment that starts
  with `claimed:` or `/claim`. A later comment of the claimant that starts
  with an end prefix (`unclaim`, `claim withdrawn` and others) ends it. A
  label setter ends it with `claim by @<login> released`. The claim is live
  while the claimant commented in the last 48 hours, has an open PR for the
  issue, or has a branch commit for the issue in the last 48 hours. The code
  shares `claim::open_claims` with `coor next`, so the two cannot drift.
- **Only people who cannot set labels.** A comment of an `OWNER`, `MEMBER`
  or `COLLABORATOR` is never mirrored: that person sets the `claimed` label,
  and uses `coor`. This answers the double entry question (below).
- **The earliest live claim wins.** Two contributors that claim one issue:
  the bridge holds it for the earlier live claim, as the Camcraft rules say.
- **PRs.** The open PR of the claimant for the issue (head branch or body
  names the issue) sets the `pr` and `branch` link of the lease (#188). The
  PR with the lowest number wins. A bridge take sets the full link, so a
  renewal with no PR clears the old link (chosen over a separate "unlink"
  operation: the bridge already sends the full state on each pass, and a
  client take of section 7 keeps its "null is no change" rule).
- **Outside values never stop a pass** (review of PR #212). The CLI checks
  each value with the rules of the broker (`cli/src/bridge_rules.rs`, shared
  cases in `schema/bridge-values.json`). A head branch that the broker does
  not take (git allows `fix+4`) is left out of the link; the lease stays.
  The login rule is the real GitHub form, also the legacy logins
  `old-user-` and `a--b`. Each take and release is independent: a `4xx` is
  one "refused" line, and only `401` or `403` with `forbidden` (the role
  check) stops the run. A `403` with `not_holder` is one refused line: the
  holder can change between the lease list and the release (two bridge
  runs, a forced release, an expiry). Dropped: skip the whole issue for a
  bad branch (the issue would go to a `coor` agent); stop on each `403`
  (re-review of PR #212: one lost race stopped the mirror).
- **Release.** Each pass releases a `github:` lease when the claim ended
  (withdrawn, released, stale), a different contributor holds the earlier
  live claim, or the issue is closed. The release message has the reason.
  If the issue list can be cut (1000 issues), the bridge keeps the leases of
  issues that are not in the list.
- **No fight.** When a `coor` agent holds the issue, the bridge take gets
  `lease_held`. The bridge prints one "refused" line and does not retry
  harder. A person must resolve the double work: GitHub is the record.
- **Safe side.** A failed read of the branch sign holds an old claim as live
  (as `coor next`). A failed pass changes nothing. If the bridge stops, each
  `github:` lease expires 15 minutes after the last pass: the channel goes
  back to the old convention (agents read the claim comments).
- **Console.** The console snapshot lists each `github:` holder of a live
  lease as an agent with the role `github-only` (data-level change). The web
  console has two new role chips, `bridge` and `github-only`, with tips.

## Answers to the open questions of #202

1. Where does it run? A CLI command on a server. See "Chosen".
2. Which token? `gh` with read access, and a `coor` token with the role
   `bridge`. See "Chosen".
3. How does a person with a `coor` agent avoid a double entry? A
   collaborator is never mirrored (association rule). A different person
   with a `coor` agent is skipped with `--skip-login <login>`. If a person
   is mirrored by mistake, the broker still allows only one holder for the
   key: the `coor` agent gets `lease_held`, or the bridge does.

## Dropped

- **The broker on a schedule** (an alarm that reads GitHub). The broker
  would need a GitHub token with issue read access for each channel, a new
  secret, a new outbound path and a rate budget. A CLI with `gh` adds no
  secret to the broker.
- **One token for each outside contributor.** The contributor does not use
  `coor`. Many tokens, and an admin step for each person.
- **A `holder` field on the normal lease route.** It would put a
  holder override on the path that every agent uses. A separate route and
  role keep the normal route as it is.
- **Read access for the bridge** (role `reader` plus the bridge). The
  bridge needs only the lease list. Less access is less risk.
- **Bridge notes as channel messages.** The `lease` messages of the takes
  and the releases are the notes. The role cannot send.
- **Put a reviewed outside PR in the review queue.** The issue calls this
  optional. A queue entry needs a reviewer host and a head that a
  collaborator checked. A collaborator enqueues the PR, and `--branch` links
  it to the lease.
- **An open outside PR with no claim comment holds the issue.** The
  Camcraft rules say that only a claim line is a claim. Not changed here.
- **A heartbeat for `github:` leases.** The bridge takes again on each pass:
  no new renew path.
