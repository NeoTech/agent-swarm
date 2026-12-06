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
READY #5831 P3 mkinney · fix(motion): ... · waits: safety-path
      head c0bc61782fc91c55a11a77ee46ed5677c60872e4 · reviews 1/1 at head: h1-grok <link> · MERGEABLE · CI none
      Maintainer: #5831 · c0bc61782fc91c55a11a77ee46ed5677c60872e4 · <decision> · "<his words>" · 2026-12-06
```

- **Mark.** `READY` when each merge condition is true except his word.
  `wait` when one more condition is not true. Then the second line ends with
  `not ready:` and the conditions: `conflicting`, `unknown`, `reviews 1/2`,
  `label needs-rework`, `label conflicts`, `CI fail`, `CI pending`,
  `change request open` (the last approve or change request of a
  collaborator other than the author is a change request).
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
  of the PR body, a collaborator account, no change request and no
  `<N> BLOCKER` with N above 0. When the PR body has no `Agent:` line, a
  review of the author's own account does not count. Two reviews of one
  agent count one time.
  A clean review of an older head shows as `reviewed at old head <sha>`.
- **Merge and CI.** GitHub's `mergeable` value and the state of the checks
  of the head (`none`, `pass`, `pending`, `fail`).
- **The prefilled line.** The `Maintainer:` line to approve the PR at this
  head, with the UTC date. He replaces `<decision>` and `<his words>`.

Order: ready PRs first, then by priority, then the oldest first.

A PR that has a `Maintainer:` line of the maintainer account for its current
head waits no more. It is not listed; the head line counts it. When the line
names an older head, the PR is listed with `Maintainer: line is for old head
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
  review slot holder.
- `P1` is read from the labels of today, also of a closed linked issue. An
  issue that had `P1` when the PR opened and lost it later is not seen.
  `Fixes` lines in commit messages are not read.
- A breaking PR waits for the cut, not for his word. The digest does not
  list it for that reason.
