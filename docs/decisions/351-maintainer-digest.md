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
   current head as the first line that is not empty (Camcraft review.md,
   Review law item 2), an `Agent:` line with an id that is not the id of the
   PR body's `Agent:` line, a collaborator account (push access), no change
   request and no blocker. One agent counts one time. Both issue comments
   and PR reviews are read, because the reviewer agents post both.
6. **`REVIEWED` mark, not `READY`.** The mark says only what the command
   reads: enough counted reviews at the head, no open change request or
   finding, not draft, `MERGEABLE`, no `needs-rework` or `conflicts`, no
   failed or pending check. The header line names what it does not read
   (the author's quick gate, the label events, the review level rows). A
   head with no check is `CI unknown`: it does not hold the mark, because
   Camcraft runs its quick gate on the author's host, but it is never shown
   as a pass.
7. **Only a merge decision for the head ends the wait.** The rules key
   `merge_decisions` lists the decisions that approve a merge (Camcraft:
   `merge`, `yes, merge`, `merge approved`, `approve merge`, `approved for
   merge`; the whole decision field, any case). The newest line of the
   maintainer account for the head decides. A PR with such a line is not
   listed, only counted. Each other decision keeps the PR listed with the
   decision shown. A line for an older head shows as "head moved, a new line
   is needed". Without `merge_decisions`, no line hides a PR.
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
12. **Findings hold the mark.** A review or a plain comment of a
    collaborator with the marker of a head as its first line and a
    `BLOCKER` or `SHOULD-FIX` finding is open until a later clean
    counted review of a different (the current) head. The parser is strict
    and fails closed. The counts come only from exactly one own canonical
    findings line (outside a `>` quote and a code block), read in full by
    one anchored form: `^(Findings|New findings):\s*<n> BLOCKER,\s*<n>
    SHOULD-FIX,\s*<n> NIT( \(inline\))?\.?$`, in the case and the singular
    of the real reviews (Camcraft PR-reviewer.md: "one line with the
    counts: `Findings: <n> BLOCKER, <n> SHOULD-FIX, <n> NIT (inline)`").
    Each other text is `findings unreadable`: open, and the review is not
    counted. That includes two canonical lines, another own `Findings:` line,
    an own line that starts with a tag whose count is 0 (`BLOCKER: x.rs:3`,
    `### SHOULD-FIX`), and a negated clean verdict (`Ready to merge: no.`,
    `Verdict: ready? No.`). A count elsewhere in the text is not read: a
    delta review quotes the earlier counts, and NeoTech/Camcraft#5702 has
    `#5781.` before a `BLOCKER:` line. The accepted and the held forms come
    from the real reviews of the PRs that waited on 2026-12-06
    (`schema/digest-review-cases.json`). A review with an own line that
    starts with `Not built` (also after a number list mark or one label of
    words: `Result:`, `Status:`, `Verdict — x`) is never counted, whatever
    its counts say, and shows `not built - maintainer look` (Camcraft
    PR-reviewer.md: "Not built" is never a clean counted review;
    NeoTech/Camcraft#5848 had a false `REVIEWED` mark).
    Dropped: a lenient count reader (`<TAG>: <n>`, `no <TAG>`, any case, the
    plural). Each delta review found a new form that failed open (the
    `<TAG>: <n>` order took the count of the item before it). Dropped: the
    clean-verdict fallback for a review without a `Findings:` line. A clean
    word can be negated (`Clean: no.`) and a blocker can be on another line,
    so it failed open. The cost: reviews that do not follow the template
    (NeoTech/Camcraft#4733, NeoTech/Camcraft#5738, a `Findings:` line with
    `(inline: 1 checked:)`) are held, and the maintainer reads them. In
    doubt, the mark is off.
    `changes requested`, `needs changes` and `needs rework` are a blocker
    only on an own verdict line (or Camcraft's verdict line `Needs changes
    before merge`), never in other text. Dropped: the largest count from the whole text (an earlier
    review's quoted counts held a clean review), and `changes requested`
    anywhere (prose about earlier findings held a clean review). Camcraft says that
    only a `BLOCKER` is a change request and that a review with only
    `SHOULD-FIX` findings is clean. The digest still counts such a review,
    but it holds the mark: the maintainer asked for rework of `SHOULD-FIX`
    findings before (NeoTech/Camcraft#5552), and in doubt the mark is off.
13. **Built-in holds that a rules file drops are named.** For
    NeoTech/Camcraft, each built-in safety path or word, maintainer path,
    wait or block label that a rules file drops, each merge decision that it
    adds, and each weaker P1, review, process or outside rule gives one
    `note:` line.
14. **`--post`** edits the comment of the same account whose first line is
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
- **Read the quick gate record and the label events for a `READY` mark.**
  The quick gate record of the author is free text in many shapes, and the
  label event rule needs the "Removed by" column of the Camcraft labels
  table. A narrower mark that says exactly what it covers is honest; a
  `READY` that reads half of the merge conditions is not.
- **Hide each PR with a `Maintainer:` line for its head.** The live run
  hid NeoTech/Camcraft#5702 ("build and review"), #5738 ("build and
  review") and #5552 ("rework ... first"): none of these is a merge word.
- **Quick gate, review level rows, review audit, label events.** These need
  reads of free text in many shapes. The digest is a help; the merger still
  reads each merge loop condition at GitHub before a merge. Listed as limits
  in `docs/digest.md`.
- **P1 at the time the PR opened.** Needs the label events of each linked
  issue. Today's label is used.
