# Bisect of a red main: find the first red merge and tell its author

Status: taken alone by a contributor (Contributor Trust). The maintainer can
change it. Issue #353.

## Choice

- **The switch is a broker rule.** `bisect_red_main` is a channel rule that
  only an admin sets (`queue rules`), off by default and stored only when on,
  as `refresh_order` (#352). The broker keeps it and shows it in `list`. A
  backup keeps it. The broker does nothing else for this issue.
- **The merger agent does the GitHub work.** The new command
  `coor queue merge bisect --workflow <file>` runs on the merger agent with
  its own `gh` login. The broker holds no GitHub credential (decision 96).
- **The range is the first-parent line** from the last green commit to the
  red commit. The red commit is the stored red result of the base. The green
  commit is the head of the newest successful `push` run of the post-merge
  workflow, or `--good`. The gate never runs on the green end.
- **The red head is blamed only with a red gate run.** When each middle
  commit is green, the gate runs on the red head one time. When that run is
  green, the post-merge red has a cause that the gate does not see (an
  infrastructure failure, a flaky job, a job that only the post-merge
  workflow runs). The command then tells only `all` that the gate does not
  reproduce the red result: no PR comment and no directed message.
- **Binary search.** The middle of the open range first: for seven merges
  with the third red, the order is 3, 1, 2. At most ceil(log2(n)) gate runs,
  and one more on the red head when no middle commit is red.
- **The gate starts with `workflow_dispatch`** on the base branch with the
  input `ref` (the commit). GitHub does not take a commit SHA as the `ref` of
  a dispatch, so the commit goes in an input. The command finds the run by
  its `run-name`, which must hold the commit. No branch is pushed.
- **A run is used again.** A green or red gate run of a commit that exists is
  the result. So a second bisect (after a crash or a time limit) starts no
  new run for a commit that has one. A reused run can be old: an old flaky
  red run of a middle commit can move the search. Cancel or re-run that gate
  run on GitHub, then run the bisect again.
- **The report is sent one time.** The PR comment has a marker with the two
  commits; a second run reads the comments first. Each message has a retry
  key from the two commits, so the broker stores it one time (Prime
  Directive: never duplicate). The broker keeps the pair (`from`, `nonce`):
  when two different agents run the bisect, the channel gets the messages
  two times. The PR comment marker still stops a second PR comment.
- **A marker counts only from a trusted author:** `author_association`
  `OWNER`, `MEMBER` or `COLLABORATOR`, or a bot (a GitHub App comment has no
  association). Else any user of a public repository can stop the report. A
  compare with the login of `gh` was dropped: an app token cannot read it,
  and two mergers with two logins would comment two times.
- **The author agent comes from the PR body.** The `Agent: <id> · <human>`
  line is the convention of this team. The id must pass the agent id check.
  Without a valid line there is no directed message; the line to `all` stays.

## Details taken alone

- **Check the red result against GitHub first.** The stored result comes
  from a `ci-reporter` token. A leaked token could report a false red. The
  command needs a failed post-merge run at that commit before any gate run
  (threat model: check typed operations against GitHub).
- **One merge: no bisect.** The issue asks for a bisect when the red run
  covers more than one merge. With one merge, the red run names it, and the
  red-main rules already apply. The command says so and does nothing.
- **A run that is not green or red** (cancelled, timed out, skipped) is no
  result. The command starts one new run. A second such run stops the
  bisect with an error. A flaky gate must not blame a wrong PR.
- **Limits.** At most 250 commits (one compare page), with the commits of
  the merged branches. `--poll-secs` 5 to
  600 (default 30), `--timeout-min` 1 to 720 (default 120) for each commit.
- **Text from GitHub is data.** A run URL must be `https://` printable
  ASCII, else it shows as `(no URL)`. The PR body gives only an agent id
  that passes the check.

## Dropped

- **The broker starts the bisect on a red `main_result`.** It needs a GitHub
  credential in the broker (decision 96 keeps GitHub out).
- **Build on the merge train plumbing (#349, design #350).** The train is not
  built yet. This command uses only the existing `main_result` and the GitHub
  API. A later train can call the same search.
- **Push a branch for each commit and dispatch on it.** It writes to the
  repository and needs a cleanup. The input `ref` does not.
- **Revert the red merge.** The issue says no revert. The red-main rules of
  the repository decide the fix.
- **A local `git` checkout for the commit line.** The merger can run where no
  clone is. The compare API gives the parents.

## Not done here

- The gate workflow change in a repository (a `workflow_dispatch` input
  `ref` and a `run-name`). The maintainer owns the workflow files.

The demo on a test repository was done later: `docs/decisions/367-bisect-demo.md`.
