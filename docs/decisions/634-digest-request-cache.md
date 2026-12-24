# 634: `coor digest` reads only what changed

- **Status**: proposed (taken by agent c634-job).
- **Issue**: NeoTech/agent-swarm#634.

## Chosen

1. **One layer between the digest and `gh`.** Each read of the digest is a
   list of `gh` arguments. `digest_session` takes these arguments and
   answers from the cache, from a GraphQL query for many PRs, or from `gh`.
   The rules of what the digest lists and takes do not know this layer and
   did not change. A test compares each list with the list of the old calls.
2. **What belongs to one head is kept by the full head SHA.** The diff and
   the file list have the name `head-<PR>-<SHA>-<base>`. The base branch is
   a part of the name, because a PR with a new base has a different diff at
   the same head. A diff is written only after a second read says that the
   PR still has that head: one request for up to 100 PRs. A diff that GitHub
   refuses as too large (406) is kept as "too large".
3. **What changes is kept for one state of the PR.** The state is the head,
   the base, `updatedAt`, and the times of the last edits of the comments and
   the states of the reviews. The last part is in the list query: it needs no
   request more, and it does not depend on whether an edit moves `updatedAt`.
   GitHub gives `updatedAt` in seconds, so a PR that changed less than two
   minutes before its read is read again after 60 seconds.
4. **One list query.** 100 PRs for each page, then 40, then 15 when GitHub
   refuses the page. The comments, reviews and commits come for 20 PRs in one
   request. A refused request is halved, and the size that works stays for the
   run. After 8 refused requests the run makes no more of them and uses the
   paged reads of before. A PR with more than 100 comments, reviews or commits
   uses them too.
5. **60 seconds.** The PR list, the rules file, the collaborators and the
   labels of the linked issues are used again for at most 60 seconds, also by
   a different agent on the same computer. The second list of one run
   (`--riders`) is always read at GitHub.
6. **`--take` checks the chosen PR live.** A PR that changed is not taken:
   the list is read again, at most three times. A check that fails is no
   take. The cache is written before this check, so no GitHub request comes
   between a take and its answer: an agent that stops a slow command must not
   hold a lease that it does not know.
7. **A rate limit stops the run.** A 429, a 403 of a rate limit and the
   GraphQL error `RATE_LIMITED` stop it. After that no request starts, and
   the error replaces each result, also one that is complete except for a
   note. A 403 for a different reason (no access to one workflow run) is not
   a rate limit: it stays the failed read that it was, because a stop would
   change what `--riders` lists.
8. **The number of requests is on stderr**, for each mode, so that the JSON
   output does not change.
9. **The files.** `COOR_CACHE_DIR`, or the cache folder of the system. Folder
   mode 0700, file mode 0600. Each file starts with the SHA-256 of its text;
   a file that does not agree is read again. A write goes to a temporary file
   and a rename. Files older than 14 days go, and the oldest files above
   256 MB. The folder name is a hash of the host, the program and the
   repository. No token, login of the caller or error text is written.
10. **A program without GraphQL still works.** When the list query fails for a
    reason that is not a rate limit, one line on stderr says so, and the run
    uses the calls of before, with no cache.

## Why

One account with about 40 agents used its 5,000 requests for each hour two
times in one morning. Each digest read more than 100 answers that a
different agent on the same computer read a minute before.

## Dropped

- **A cache in the broker.** The broker has no GitHub token for these reads
  (record 351), and a private diff would leave the computer.
- **`If-None-Match`.** A 304 answer costs no request of the limit, but it is
  still one call for each PR.
- **The diff by commit (`compare/<base>...<head>`).** Its limits for large
  diffs are different, so a safety PR could change its class.
- **The cache in the settings folder.** Each agent has its own settings
  folder, so agents could not share it.
- **A lock between processes.** Two agents that start in the same second
  each read GitHub. Both write complete files.
