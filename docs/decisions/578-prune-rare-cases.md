# 578: rare cases of `coor repo prune` and `coor repo restore`

Status: taken by an agent for issue #578. Not an owner decision. It adds to
[530](530-repo-prune.md).

## Chosen

1. **A cut line must have an end that makes it an object of strings.** Before,
   a line with no such end counted as cut, for example `"tip":n`. `append`
   writes only strings, so the check now tries each place where a write can
   stop and refuses the line when no end fits. The test that cuts an entry at
   each byte pins that a real cut write is still accepted.
2. **The first bytes of a cut character count as a character.** In a branch
   name such a cut is still a cut write. In a tip it is an error, because a
   tip has only ASCII characters.
3. **An all-zero id is not a commit id**, with 40 and with 64 digits. git uses
   it for "no object", and `updateRefs` reads it as a delete. The check is in
   `is_commit`, so it is the same for the log and for the answers of GitHub.
4. **`--closed-days` reads the PR that closed last.** GitHub has no order by
   close time for the PRs of a branch, so the command finds it in the answer.
   Its head must be the tip, as before. A PR with no close time counts as the
   last one and keeps the branch.
5. **One run at a time deletes with one log.** The second read, the log entry
   and the delete of one branch are behind the lock file `<log>.lock`. Then a
   slow run cannot add an old tip after the entry of a real delete. A second
   run waits for one branch, not for the full run.

## Dropped

- A mark in the log for a failed delete. A delete can fail for the command
  and work on GitHub (a lost answer). With the mark, `restore` would skip a
  branch that is gone.
- A lock on the log itself for the full time. On Windows a different process
  cannot read a locked file, so `restore` and the first check of a second run
  would fail.
- A removal of the lock file at the end. A run that waits for the old file
  and a run that makes a new one would both hold a lock.

## Limits

- The lock is for one log file. Two runs with different logs, or on two
  machines, do not wait for each other. Each log then has its own entries.
