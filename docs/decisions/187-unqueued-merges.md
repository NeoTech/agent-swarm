# Report the merges that are outside the merge queue

Status: proposed - waits for the maintainer. Issue: #187. The owner approved
the design "report only, never blocks anything".

## Chosen

- **A CLI command, `coor queue merge audit`.** Options: `--repo` (default:
  the channel name), `--base` (default `main`), `--since` (`<N>m`, `<N>h` or
  `<N>d`; default `24h`, at most `14d`) and `--post`. It prints one line for
  each finding and one summary line.
- **GitHub is read with the GitHub CLI.** The command runs
  `gh pr list --state merged` with `--base`, a `merged:>=` search and the
  JSON fields `number`, `headRefOid`, `baseRefName`, `mergedAt` and
  `mergedBy` as a child process, the same way as `coor next` (`COOR_GH`
  names another program). The child holds the GitHub login. coor and the broker never read a GitHub token.
- **The queue log is the channel log.** The broker writes the events
  `queue_enqueued`, `queue_taken` and `queue_released` of kind `merge` into
  the message log. The command reads them with the replay route and a
  `reader` token. A binary search on the sequence numbers finds the start
  of the window, so the command does not read the whole log. Only events
  from the agent `broker` with the kind `event` count: a client cannot send
  an event.
- **The match rule.** A merge is queued when a `queue_taken` or
  `queue_released` event has the same PR, head and base, from 15 minutes
  before the GitHub merge time to 5 minutes after it. The 15 minutes are the
  merge lease hard limit (10 minutes) and 5 minutes of clock difference
  between GitHub and the broker. Each other merge is a finding, with a
  reason: no merge queue entry, enqueued but no lease taken, or a lease for
  a different head.
- **"Outside the queue", not "violation".** A person who merges by hand is
  not bound by the queue rule (AGENTS.md: "This rule is for agents"). The
  text of each finding starts with `outside the queue:`. The exit code is 0
  when the report runs.
- **`--post` sends one message for each finding to `all`.** The retry key
  is `merge-audit-<pr>-<head 12>-<merge time>`. The broker keeps retry keys
  for the log retention, so a repeat run (for example each hour) sends no
  second message for the same merge. Posting needs a `sender` token.
- **Log coverage.** When the broker deleted old messages, a merge in the
  first 15 minutes of a 14-day window can have its lease in the deleted
  part. Such a merge is marked `not covered`, not `outside the queue`, and
  is not posted.
- **No change to the queue entry schema.** Issue #188 adds branch and PR
  fields at the same time. This command reads only the existing event body
  fields `kind`, `pr`, `head` and `base`.

## Why

- The broker never reads GitHub and holds no GitHub token
  (docs/dataflow.md, docs/decisions/96-remove-github-app.md). A broker-side
  check would need a token or a webhook. The CLI already calls `gh` for
  `coor next`, so the audit adds no new trust path.
- A report is enough for the found problem (#156: four merges after a
  freeze message): the coordinator sees each merge outside the queue after
  a batch or a cut, and can act.

## Dropped

- **A broker check with a GitHub webhook or a GitHub App.** It needs a
  secret in the broker and a public route. The GitHub App was removed
  (decision 96).
- **A GitHub required status check that blocks a merge.** The owner asked
  for report only. A check also does not see a merge by an administrator
  who bypasses the rule.
- **Match on the PR only.** A lease for an old head does not cover a merge
  of a newer head that nobody reviewed in the queue.
- **Read the full log each run.** Up to 14 days of messages; the binary
  search reads about 20 small pages instead.
- **A worker-side route.** The broker has no GitHub reader, and a new route
  would change the protocol for a report.
