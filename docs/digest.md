# Maintainer digest (`coor digest`)

`coor digest` lists each open pull request that waits for the maintainer's
word, so that he can give his word for all of them in one sitting
(NeoTech/agent-swarm#351). The command is read-only and optional. It
changes no label and approves nothing. Only `--post` writes, and only one
comment.

```text
coor digest                                 # NeoTech/Camcraft, built-in rules
coor digest --repo owner/repo               # a different repository
coor digest --rules digest.toml             # local rules file
coor digest --post 681                      # also write it as one comment on #681
```

The data comes from the GitHub CLI (`gh`, or the program in `COOR_GH`) with
its own login. The command does not need a broker, a channel or a token.

## What it prints

Each PR that waits has three lines:

```text
REVIEWED #5831 P3 mkinney · fix(motion): ... · waits: safety-path
      head c0bc61782fc91c55a11a77ee46ed5677c60872e4 · reviews 1/1 at head: h1-grok <link> · MERGEABLE · CI unknown
      Maintainer: #5831 · c0bc61782fc91c55a11a77ee46ed5677c60872e4 · <decision> · "<his words>" · 2026-12-06
```

- **Mark.** `REVIEWED` when each condition that the digest reads is true:
  the counted reviews at the head, no open change request or finding,
  `MERGEABLE`, not a draft, no block label, and no failed or pending check.
  It is not a merge check and does not say that the PR can merge. It does
  not read the author's quick gate (merge loop condition 4), the label
  events (condition 3) or the review level rows; and a head with no check is
  `CI unknown`, not a pass. The header line of the digest says this too.
  `wait` when one condition is not true. Then the second line ends with
  `not reviewed:` and the conditions: `conflicting`, `unknown`,
  `reviews 1/2`, `label needs-rework`, `label conflicts`, `CI fail`,
  `CI pending`, `draft`, `change request open` (the last approve or change
  request of a GitHub review of a collaborator other than the author is a
  change request), and `findings open at <head>: <n> BLOCKER, <n>
  SHOULD-FIX <link>` (or
  `findings open at <head>: findings unreadable <link>`), and
  `not built - maintainer look at <head> <link>`.
- **Not built.** A review whose own verdict line (outside a `>` quote and a
  code block) starts with `Not built` (`Not built - needs a maintainer
  look`, `Not built: ...`, `Verdict: Not built ...`) is never counted and
  never gives `REVIEWED` (Camcraft PR-reviewer.md: "Not built" is never a
  clean counted review). The line shows `not built - maintainer look`. A
  `not built` later in a line (`Run: read only, not built`) is not the
  verdict.
- **Findings.** A review or a plain comment of a collaborator whose first
  line is the marker of a head, with a `BLOCKER` or a `SHOULD-FIX`, holds
  the mark. The counts come only from the review's own lines, outside a `>`
  quote and a code block: the first `Findings: <n> BLOCKER, <n> SHOULD-FIX,
  <n> NIT` line (or `New findings:` of a delta review) that names a tag.
  A count is `<n> <TAG>`, `no <TAG>` or `<TAG>: <n>`, in any case and also
  in the plural (`2 BLOCKERS`, `2 should-fixes`). A `BLOCKER` count that is
  not there or cannot be read, or a `SHOULD-FIX` that is named but has no
  count that can be read (`one SHOULD-FIX`, `#12 SHOULD-FIX`), gives
  `findings unreadable`: open, and the review is not counted. Without a
  `Findings:` line, the first own verdict line gives the counts: a clean
  verdict (`Verdict: clean ...`, `Verdict: Ready ...`, `Clean: ...`,
  `Clean - ...`, `Ready to merge ...`, `Counted review of <sha>: clean ...`,
  `No findings`) or a verdict that asks for changes. There a `BLOCKER` that is
  not named is zero, and a `SHOULD-FIX` that is not named is zero only when
  no own line of the review names `SHOULD-FIX`. Each other text is
  `findings unreadable`. The real review texts that pin these forms are in
  `schema/digest-review-cases.json`.
  Counts in other text (quoted earlier counts, `BLOCKER:` lines, `#5781`)
  are not read.
  `changes requested` is a blocker only on a `Verdict:` line or the verdict
  line `Needs changes before merge`. A GitHub `CHANGES_REQUESTED` state is
  a change request; it is not necessary. The findings end only when a clean counted review of the
  current head comes later and the findings were on a different head. A
  withdrawal in a comment is not read: the findings stay open. A review with
  `SHOULD-FIX` findings only still counts as a review (Camcraft: a clean
  review), but it holds the mark.
- **Priority.** The priority label of the PR. A PR without one takes the
  highest priority label of an open issue that it links (`Fixes #N`,
  `Refs #N`). `P-` means none.
- **Wait reasons.**

  | Reason | Means |
  | --- | --- |
  | `P1` | the PR or an issue that it links has `P1`; a linked issue that cannot be read counts as `P1` |
  | `safety-path` | the PR changes a path of the safety floor (test 1) |
  | `safety-word` | a changed line, file name or hunk header has a check word (test 2) |
  | `safety (diff not read)` | the diff or the file list could not be read; in doubt, a safety PR |
  | `maintainer-path` | the PR changes a file in `.github/` |
  | `outside` | the author has no push access (Camcraft: an ordinary outside PR waits for `mkinney` or `qsmits`, each other outside PR for the maintainer) |
  | `process` | a line of the PR body starts with `Loosened rules:` (after `-`, `#`, `*` or `>`) |
  | `needs-maintainer`, `held-for-merge` | the label is on the PR |

- **Head and reviews.** The full head SHA. The counted reviews at that head,
  with the agent id and the link of each, and the number that the PR needs
  (2 for a `P1`, else 1). A review counts when it has the marker
  `<!-- pr-reviewer: <full head> -->` for the current head, an
  `Agent: <id> · <account>` line whose id is not the id of the `Agent:` line
  of the PR body, a collaborator account, no change request and no blocker.
  The marker counts only as the first line that is not empty (Camcraft
  review.md, Review law item 2); a record that quotes it further down is not
  a review. When the PR body has no `Agent:` line, a
  review of the author's own account does not count. Two reviews of one
  agent count one time.
  A clean review of an older head shows as `reviewed at old head <sha>`.
- **Merge and CI.** GitHub's `mergeable` value and the state of the checks
  of the head (`unknown` when the head has no check, `pass`, `pending`,
  `fail`).
- **His word.** A `Maintainer:` line for the head whose decision is not a
  merge decision shows as `his word for this head (not a merge decision):
  "<decision>"`.
- **The prefilled line.** The `Maintainer:` line to approve the PR at this
  head, with the UTC date. He replaces `<decision>` and `<his words>`.

Order: `REVIEWED` PRs first, then by priority, then the oldest first.

Only a `Maintainer:` line of the maintainer account for the current head
whose decision is a merge decision of the rules (`merge_decisions`; the
whole decision field, any case) ends the wait. That PR is not listed; the
head line counts it. The newest line for the head decides. Each other
decision ("build and review", "rework the findings first", "merge after the
rework") keeps the PR listed, with the decision shown. When the line names
an older head, the PR is listed with `Maintainer: line is for old head
<sha>: head moved, a new line is needed` (the newest line names the head).
A posted digest and a line that still holds `<decision>` or `<his words>`
are never read as his word. Drafts are not listed.

## The rules

The rules come from, in this order:

1. `--rules <file>`;
2. `.coor/digest.toml` in the default branch of the repository;
3. the built-in profile [`schema/digest-camcraft.toml`](../schema/digest-camcraft.toml),
   which mirrors NeoTech/Camcraft `docs/process/merge.md` (merge loop
   conditions 3 to 5), `docs/process/review.md` ("A safety PR is read from
   the diff") and the merge-ready skill, step 3.

A rules file has the same keys as the built-in profile. A read error other
than "not found" stops the command; it does not fall back to the profile.
For NeoTech/Camcraft, a rules file that drops a built-in hold (a safety
path or word, a maintainer path, a wait or block label, a weaker P1, review,
process or outside rule, or an added merge decision) gives one `note:` line
for each.

## `--post <issue>`

The digest goes into one comment on the issue, in a code block, after the
first line `<!-- coor-digest -->`. A repeat run edits the comment of the same
GitHub account that starts with that line. It does not add a second one.
A digest longer than a GitHub comment (65,536 characters) is refused.

## Limits

The digest is a help for the maintainer, not the merge check. The merger
still reads each merge loop condition at GitHub before a merge.

- It does not check the quick gate of the author, the review level rows, the
  review audit, the label events (who removed a hold label) or the broker's
  review slot holder. The `REVIEWED` mark does not cover them.
- A process PR waits only by a `Loosened rules:` line in its body. A process
  PR that the review found to loosen a rule (merge loop condition 5) is not
  seen.
- A head that follows a reviewed head or a `Maintainer:` line in class SAME
  or MECHANICAL is not read as that head: the review and the line count only
  for the exact head.
- `P1` is read from the labels of today, also of a closed linked issue. An
  issue that had `P1` when the PR opened and lost it later is not seen.
  `Fixes` and `Refs` lines in commit messages are not read; only the PR
  body and GitHub's closing references are.
- A breaking PR waits for the cut, not for his word. The digest does not
  list it for that reason.
