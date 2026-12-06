# 351: maintainer digest (`coor digest`)

- **Status**: proposed (taken by agent coor351-mkinney).
- **Issue**: NeoTech/agent-swarm#351.

## Chosen

1. **GitHub through the GitHub CLI.** `coor digest` runs `gh` as a child
   process (`gh pr list --json`, `gh pr diff`, `gh api --paginate`), as
   `coor next` and `coor queue merge audit` do (`issue_source::run_program`,
   `COOR_GH`). coor reads no GitHub token.
2. **No broker.** The command needs no channel, settings or token. It reads
   GitHub only.
3. **Rules as data.** A TOML file with the keys of
   `schema/digest-camcraft.toml`. Order: `--rules <file>`, then
   `.coor/digest.toml` of the repository (read with
   `gh api -H "Accept: application/vnd.github.raw+json"`), then the built-in
   Camcraft profile. Only an HTTP 404 falls back to the profile. Each other
   read error stops the command, so a broken read never gives a silent
   different rule set.
4. **Built-in profile** from NeoTech/Camcraft `upstream/main` (read-only):
   `docs/process/merge.md` merge loop conditions 3 to 5,
   `docs/process/review.md` "A safety PR is read from the diff" (the paths
   and the words `collision`, `collid`, `gouge`), and the merge-ready skill
   step 3 (P1 needs two counted reviews; the `Maintainer: #<PR> · <full head
   sha> · <decision> · "<his words>" · <UTC date>` line of the account
   `NeoTech`).
5. **Counted review** = a `<!-- pr-reviewer: <sha> -->` marker for the
   current head, an `Agent:` line with an id that is not the id of the PR
   body's `Agent:` line, a collaborator account (push access), no change
   request and no `<N> BLOCKER` with N > 0. One agent counts one time. Both
   issue comments and PR reviews are read, because the reviewer agents post
   both.
6. **Ready mark** = not draft, `MERGEABLE`, enough counted reviews, no
   `needs-rework` or `conflicts`, CI not failed or pending. A head with no
   check counts (`CI none`): Camcraft runs its quick gate on the author's
   host, not as a PR check.
7. **His word for the head ends the wait.** A PR with a `Maintainer:` line of
   the maintainer account for its current head is not listed, only counted.
   A line for an older head shows as "head moved, a new line is needed".
8. **Three lines for each PR** (summary, head and reviews, prefilled line).
   The issue asked for one line. The full head and the review links make one
   line too long to read, and the `Maintainer:` line must stand alone so that
   he can copy it.
9. **Word test only when the path test did not hit.** It saves one diff read
   for each safety-path PR. A diff that cannot be read (for example too
   large for `gh pr diff`) makes the PR a safety PR, as the Camcraft rule
   says ("in doubt").
10. **In doubt, it waits.** A linked issue that is not in the open list
    (closed, or past the list limit) is read one by one; a failed read
    counts as `P1`. A failed file list (100 files or more) counts as a
    safety PR. The independent review of this change found these gaps.
11. **A posted digest is never his word.** A comment that starts with
    `<!-- coor-digest -->` and a line with `<decision>` are skipped.
12. **`--post`** edits the comment of the same account whose first line is
    `<!-- coor-digest -->`, else adds one. The digest is in a code block with
    a fence longer than each backtick run of the text.

## Why

The maintainer finds the PRs that wait for him one by one (24 of 35
merge-ready PRs on 2026-12-06). A digest that the rules of the repository
drive lets him decide them in one sitting. A rules file keeps Camcraft rules
out of the code, so other repositories can use it.

## Dropped

- **The broker's GitHub reader.** The broker reads GitHub only for its queue
  checks. A digest through the broker would need a new route and a token for
  a read that `gh` already does with the user's own login.
- **Parse the Camcraft process files at run time.** Prose rules change words
  often; a parser of prose would break silently. A small data file is
  checked at load and fails clean.
- **Quick gate, review level rows, review audit, label events.** These need
  reads of free text in many shapes. The digest is a help; the merger still
  reads each merge loop condition at GitHub before a merge. Listed as limits
  in `docs/digest.md`.
- **P1 at the time the PR opened.** Needs the label events of each linked
  issue. Today's label is used.
