# Red main bisect demo

This is the demo of `coor queue merge bisect` (#353, #367). The command and
its steps are in `docs/protocol.md` section 20.2. The demo makes a red
post-merge run that covers several merged PRs, and runs the real command.

The demo uses:

- a throwaway public repository on GitHub (its name starts with
  `coor-bisect-demo`), with GitHub-hosted runners;
- a local broker: the Worker in Miniflare on your computer, with the local
  test identities (no Cloudflare account);
- the `coor` CLI, git and the GitHub CLI.

## Offline run (no network)

The same scenario and the same checks run with a local bare git repository
as the origin and a stand-in for `gh api`. They are part of `npm test`.

```sh
cargo build -p coor
cd worker && npm ci && npm run test:bisect-demo
```

## Run on GitHub

1. Make a public repository with a first commit on `main` (a README), for
   example `<owner>/coor-bisect-demo`. The demo pushes to its `main`, so use
   the repository for nothing else.
2. Log in with the GitHub CLI with access to that repository (contents,
   workflows, pull requests and actions write), and let git use it:
   `gh auth setup-git`.
3. Run the demo from this repository:

   ```sh
   cargo build -p coor
   cd worker && npm ci
   npm run demo:bisect -- --repo <owner>/coor-bisect-demo --out <folder>/report.json
   ```

   Use a folder outside this repository: the report has the name of the
   repository owner.

GitHub makes the merge commits with the name and the email address of the
`gh` login. They are public in the demo repository. To hide the address, set
"Keep my email addresses private" in the GitHub email settings first.

When the demo stops with an error, `main` of the demo repository can stay red
and PRs can stay open. Run it again: it starts with a new green commit. Close
the old PRs by hand, or delete the repository.

The run makes ten workflow runs: five post-merge runs and five gate runs.
A public repository uses no billed minutes. The command checks the report
and stops with exit status 1 when a check fails. A second run on the same
repository is possible: each run uses new branch and file names.

## What the demo does

The template in `demo/red-main-bisect/` has two workflows. The gate
(`workflow_dispatch` with the input `ref`, and a `run-name` that holds it)
is red when a file in `src/` has the line `RED`. The post-merge workflow
(`push` on `main`) runs the gate and one smoke check more.

Each phase starts with a green commit on `main`. Then it merges its PRs
with merge commits. The title of each merge commit but the last has
`[skip ci]`, so one post-merge run covers all the merges.

| Phase | Merges | Cause of the red result | Gate runs, in order | Report |
| --- | --- | --- | --- | --- |
| `culprit` | 7 | merge 3 breaks the gate | 3 red, 1 green, 2 green | one comment on the PR of merge 3, one message to its author agent, one line to `all` |
| `smoke` | 2 | only the smoke check is red | 1 green, 2 green | one line to `all`; no PR is blamed |

In each phase the command runs three times:

1. With the rule `bisect_red_main` off: no GitHub call, no message.
2. With the rule on: the search and the report.
3. With the rule on again: the same gate runs, and no new gate run, comment
   or message.

## The report

The report is JSON. For each phase it has the PRs with their merge commits,
the post-merge run, and the three runs of the command (`off`, `first`,
`second`): the output, the gate runs with their URLs, each call of `gh`
that the command made (`calls`), the new messages and the comments of each
PR. `worker/scripts/bisect_demo/check.mjs` holds the checks.
