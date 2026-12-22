# 530: delete the finished branches of a fork

Status: taken by an agent for issue #530. Not an owner decision.

## Chosen

1. **`coor repo prune` and `coor repo restore`.** Both are a dry run without
   `--apply`.
2. **GitHub finds the PRs of a branch.** `Ref.associatedPullRequests` of the
   GraphQL API gives each PR with the branch as its head, in each
   repository. The user does not name the base repository, and an open PR to
   a different repository also keeps the branch.
3. **The tip must be the head of the PR.** The rule is for a merged PR and,
   with `--closed-days`, also for a closed one. The issue asks for it only
   for a merged PR. Commits after the close are in no PR, so the branch
   stays.
4. **The base of an open PR in the fork stays.** GitHub closes a PR when its
   base branch goes.
5. **GitHub does the last check of the tip.** `--apply` reads the branch and
   its PRs again. Then it sends `updateRefs` with `beforeOid`: GitHub
   deletes the branch only when its tip is that commit. The REST delete has
   no such check.
6. **The log comes before the delete.** The entry is on the disk first. If
   the log cannot be written, the run stops. After a failed delete the log
   has an entry too many; `restore` does not touch a branch that exists.
   `prune` reads the log before the first GitHub call and refuses one that
   `restore` cannot read. The user repairs it or names another with `--log`.
   A write that fails can leave a cut last line (#564). `restore` names that
   line and uses the lines before it. Its branch was not deleted, because the
   delete comes after the write. A line is cut only when its text ends too
   early and all before the end is good. A last line with a wrong value (for
   example, a tip that is not a commit id) is an error, also with no line
   end: an older tip must not take its place. `prune` still refuses a cut
   log. It does not remove the cut line itself: a second run can write to the
   same log at the same time, and a shorter file can lose its entry.
   A tip with no end is also a wrong value when its first part cannot start a
   commit id.
   Two runs can use the same log. Each write holds a lock on the file, and
   the run reads the log again behind that lock. If another run damaged the
   log after the first check, the run stops before the delete.
7. **Only a fork.** A repository that is not a fork is refused: its branches
   can belong to other people.
8. **Protected patterns** come from `--protect`, from `[repo_prune] protect`
   in `config.toml` and from the branch protection of GitHub.
9. **A branch with a token in its name stays.** A token must not go into the
   log or the output. Without the name, the log cannot bring the branch back.
   The output shows `<redacted>` for the name.

## Dropped

- A delete with `git push --force-with-lease`: it needs a clone of the fork.
- A run in a headless session: the session guard refuses the command with any
  settings folder. The other refused commands are refused only with the
  folder of the agent, but `coor repo` works with the GitHub login, which
  `--home` does not change.
- A branch with no PR: the command cannot know if it holds work, so it
  stays.
