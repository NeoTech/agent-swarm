# Demo of the red main bisect on a test repository

Status: taken alone by a contributor (Contributor Trust). The maintainer can
change it. Issue #367, follow-up of #353. How to run it:
`docs/red-main-bisect-demo.md`.

## Choice

- **A script, not a one-time manual run.** `npm run demo:bisect` does the
  full scenario and checks the result. The maintainer can run it again after
  a change of the command.
- **The broker is local** (Miniflare), as in the merge train demo (#349).
  GitHub is real. The demo reads the post-merge run at GitHub and reports it
  with `coor queue merge main-result`, as a CI reporter does.
- **One red run covers several merges through `[skip ci]`.** GitHub starts
  no `push` run for a head commit with this text. The title of each merge
  commit but the last has it. So the number of post-merge runs does not
  depend on timing. A `workflow_dispatch` run does not read it.
- **Seven merges with the third red.** It is the example of
  `docs/decisions/353-red-main-bisect.md`, with the order 3, 1, 2.
- **A second phase with a red result that the gate does not see.** It shows
  that the command blames no PR.
- **The calls of `gh` are recorded.** The demo gives the command a small
  shell wrapper as `COOR_GH`. The wrapper writes each call to a file and
  runs the real `gh`. The checks read the calls: the dispatch with
  `inputs[ref]`, the run list filters and the compare page.
- **The same checks offline and on GitHub** (`bisect_demo/check.mjs`). The
  offline test of `npm test` uses a stand-in for `gh api`.
- **The demo refuses a repository whose name does not start with
  `coor-bisect-demo`.** It pushes to `main` of that repository.

## Result on GitHub (2026-12-12)

The demo ran one time on the throwaway repository that #367 names. Each
check passed. The command needed no change.

| Phase | Post-merge run | Gate runs, in order | Report |
| --- | --- | --- | --- |
| `culprit`, PRs 1 to 7 | 48926641172 red | merge 3: 48926675491 red; merge 1: 48926688938 green; merge 2: 48926708221 green | one comment on PR 3, one message to its author agent, one line to `all` |
| `smoke`, PRs 8 and 9 | 48926791820 red | merge 1: 48926816225 green; merge 2: 48926837268 green | one line to `all`, no comment |

With the rule off, the command made no GitHub call. The second bisect of
each phase started no gate run and added no comment and no message.

GitHub showed one detail that the tests did not have: a queued run has the
workflow name as its title until GitHub knows the `run-name`. A read of the
run list during the demo showed it; the report does not keep it. The command
then sees no run of the commit and reads again, so it starts no second run.
But a command that stops in these seconds and starts again can start a
second gate run of the same commit. The result stays correct. The stand-in
of the offline test now does the same.

Not shown on GitHub: a cancelled or timed-out gate run, and a comment list
of more than one page. Unit tests pin the cancelled run (#353).

## Dropped

- **A live test file with the tag `integration`.** The command does the same
  checks, so a second entry point has no use.
- **One push with several merge commits.** The demo merges each PR with the
  GitHub API, so `merge_commit_sha` is the one that the command reads.
