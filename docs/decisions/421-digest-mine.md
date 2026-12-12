# `coor digest --mine`: what changed on my PRs

Status: decided by the worker of #421. The maintainer can change it.

## Problem

`coor digest` (#351, #354) lists the PRs that wait for the maintainer. An
author asks the opposite question: what changed on *my* PRs since I last
looked (new reviews, label changes, a new head of main that conflicts, CI
results). #421 asks for `coor digest --mine` (or `--author <login>`), or a
docs recipe with the `gh` queries. Done means: the command or the recipe,
with a test on recorded GitHub data.

## Chosen

- **A command, not a recipe.** A recipe cannot keep the time of the last
  run, cannot remove the changes that were already shown, and cannot see a
  conflict that comes or goes (GitHub has no timeline event for it).
- **Options.** `--mine` reads the PRs of the login of the GitHub CLI
  (`gh api user`). `--author <login>` reads the PRs of that login and
  implies `--mine`. Many agents share one GitHub account, so each agent
  keeps its own state (below). `--rules` and `--post` are refused with
  `--mine`: the command writes nothing on GitHub.
- **State for each agent.** The last run is stored in the settings folder of
  the agent (`--home`, then `COOR_HOME`, then `~/.coor`), in
  `digest-mine.json`, with one entry for each repository and author: the
  time of the run, the open PRs then (title, head, base, mergeable state)
  and the keys of the changes of its last 10 minutes. The write goes
  through a temporary file and a rename. A file that cannot be read stops
  the command; it is not replaced. A failed GitHub read stops the command
  before the write, so the next run reads the same window again.
- **The window.** From the last run, minus 10 minutes (GitHub can show an
  event after its own time stamp); a change whose key the last run stored
  is not listed again. The first run reads the last 24 hours.
- **The GitHub reads.** One `gh pr list --author <login> --state open` with
  the head, base, mergeable state, times and `statusCheckRollup`. Then the
  REST timeline (`repos/<repo>/issues/<n>/timeline`) only of each PR that
  GitHub updated in the window and of each PR that left the open list.
  The `--jq` filter keeps only the first `Agent:` line of a comment or a
  review and the first line of a commit message: no other comment text
  goes into the output.
- **The changes.** Timeline events: review (with its state), comment,
  label `+`/`-`, commit, force-push, merged (a merged PR does not also show
  `closed`), closed, reopened, ready for review, draft again. From the
  state: `opened` (a new PR in the window), `new head` (a head change with
  no commit or force-push line for it), `conflicts with <base>` (mergeable
  went to `CONFLICTING`), `no conflict with <base> now`, `left the open
  list` (no merged or closed event in the window). From the checks: each
  check run or commit status that completed in the window, with its
  result. A pending check is not a result and is not listed. A pending
  review (not submitted, no time) is not listed and does not stop the run.
- **`UNKNOWN` merge state.** GitHub gives `UNKNOWN` while it computes the
  state. The stored state then keeps the last known value, so a conflict
  that ends after an `UNKNOWN` run is still listed, and a conflict that
  stays is not listed twice.
- **The output.** One header line with the window, one count line, then one
  line for each change, newest first: `<UTC time> #<PR> <change> ·
  <title> · <link>`. A change that comes from the state has the time of the
  run. A comment or review shows `by <login> (agent <id>)` when its body has
  an `Agent:` line.
- **The test on recorded GitHub data.** `schema/digest-mine-recorded.json`
  holds the stdout of the real calls of the command for the PRs of the
  author `NeoTech` in NeoTech/Camcraft (recorded 2026-12-12T01:22:31Z) and
  of NeoTech/agent-swarm#419 (for the check runs). Each agent id is
  replaced with `agent-<n>` and one login in a commit subject with
  `a contributor`; nothing else is changed. The test replays them in two
  runs: the first lists 41 changes on 6 PRs, the second lists none and
  reads no timeline.

## Dropped

- **A docs recipe only.** See above.
- **A state on GitHub** (a comment or a label). The question is private to
  the author; a write would also make an event for the other readers.
- **The REST check-runs route for each PR.** `statusCheckRollup` of the PR
  list gives the same results in one call.
- **Leaving out the changes of the author's own account.** Many agents
  share one account, so a review by `mkinney` is often news to the author
  `mkinney`.
- **Comments on lines of the diff** (review comments). The review that
  holds them is listed.
