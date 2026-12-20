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
coor digest --mine                          # what changed on my PRs (below)
coor digest --riders                        # which of my PRs can ride a train (below)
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
- **Not built.** A review with an own line (outside a `>` quote and a code
  block) that starts with `Not built` is never counted and never gives
  `REVIEWED` (Camcraft PR-reviewer.md: "Not built" is never a clean counted
  review). The line can have a number list mark (`1.`, `2)`) or one label
  of words (`Verdict:`, `Result:`, `Status:`, `Verdict - x`, `Verdict — x`)
  before it. The line shows `not built - maintainer look`. A `not built`
  later in a line (`Run: read only, not built`) is not the verdict.
- **Findings.** The parser is strict and fails closed. A review or a plain
  comment of a collaborator whose first line is the marker of a head is
  read only from its own lines, outside a `>` quote and a code block. Its
  findings can be read only when exactly one own line is a canonical
  findings line, read in full by one anchored form:

  ```text
  ^(Findings|New findings):\s*<n> BLOCKER,\s*<n> SHOULD-FIX,\s*<n> NIT( \(inline\))?\.?$
  ```

  Only this case and the singular tags (the forms of the real reviews in
  `schema/digest-review-cases.json`). Each other text is `findings
  unreadable`: open, and the review is not counted. That includes no
  canonical line, two of them, another own line that starts with
  `Findings:` or `New findings:`, an own line that starts with a tag whose
  count is 0 (`BLOCKER: x.rs:3`, `### SHOULD-FIX`), and a negated clean
  verdict (`Ready to merge: no.`, `Clean: no.`, `Verdict: ready? No.`,
  `Verdict: not clean`). A clean verdict line without the canonical line
  (`Verdict: clean. 0 BLOCKER, ...`) is not read.
  Counts in other text (quoted earlier counts, `BLOCKER` later in a line,
  `#5781`) are not read.
  `changes requested`, `needs changes` and `needs rework` are a blocker
  only on an own verdict line (`Verdict: ...`, `Status: ...`) or at the
  start of an own line (`Needs changes before merge`). A GitHub
  `CHANGES_REQUESTED` state is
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

A rules file has the same keys as the built-in profile. The `[riders]` table
is optional; only `--riders` reads it. A read error other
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

## `--mine`: what changed on my PRs

An author asks the opposite question: what changed on *my* PRs since I last
looked (NeoTech/agent-swarm#421).

```text
coor digest --mine                          # the PRs of the gh login
coor digest --author qsmits                 # the PRs of this login
coor digest --mine --repo owner/repo --home ~/agents/w1/coor
```

It prints one line for each change since the last run of this settings
folder, newest first. The first run reads the last 24 hours.

```text
coor digest --mine of NeoTech/Camcraft for NeoTech at 2026-12-12T01:22:31Z (since the last run at 2026-12-11T17:10:00Z; read-only)
41 changes on 6 PRs, newest first.
2026-12-12T01:22:31Z #5901 no conflict with main now · fix(verify): stand down the crossing law for ...
2026-12-11T23:24:45Z #5901 review commented by mkinney (agent agent-12) · fix(verify): ... · https://github.com/...
2026-12-11T19:46:36Z #6620 label +P4 by NeoTech · feat(post): Klartext accepts thread mill; pro...
2026-12-11T18:00:18Z #6609 closed by NeoTech · train 15: #6313, #6533, #6432
```

- **Changes.** A review (with its state), a comment, a label `+` or `-`, a
  commit, a force-push, `merged`, `closed`, `reopened`, `ready for review`,
  `draft again`, `opened`, `new head <sha>` (a new head with no commit
  line), `conflicts with <base>: merge <base> in` (GitHub's mergeable state
  went to `CONFLICTING`), `no conflict with <base> now`, `left the open
  list`, and `CI <check>: <result>` for each check that completed. A
  pending check is not listed. A comment or review whose body has an
  `Agent:` line shows the agent id, because many agents share one account.
- **The state.** The time of the run, the open PRs and the keys of the last
  minutes are in `digest-mine.json` in the settings folder (`--home`, then
  `COOR_HOME`, then `~/.coor`), one entry for each repository and author.
  A run reads again 10 minutes before the last run and does not list a
  change twice. Give each agent its own settings folder, as for the other
  commands.
- **GitHub.** One PR list, then the timeline of each PR that GitHub updated
  in the window and of each PR that left the open list. Nothing is
  written on GitHub. A failed read stops the command and stores nothing,
  so the next run reads the same window. A state file that cannot be read
  stops the command; move it aside to start again.
- **Limits.** A conflict that came and went between two runs is not seen.
  When GitHub gives `UNKNOWN` (it still computes the state), the last known
  state is kept, and the change shows at a later run. A pending review
  (not submitted) is not listed.
  Only the checks of the current head are read. Comments on lines of the
  diff are not listed (their review is). A PR that was opened and closed
  between two runs is not listed.

## `--riders`: which of my PRs can ride the next train

A contributor agent tells the merge session which PRs of its account can
ride the next train, with the exact heads (NeoTech/agent-swarm#535).
`--riders` reads this at GitHub. It writes nothing on GitHub and nothing on
the broker. It is not the merge check: the merger reads each condition
again before a merge.

```text
coor digest --riders                        # the PRs of the gh login
coor digest --riders --author qsmits        # the PRs of this login
coor digest --riders --repo owner/repo --rules digest.toml
```

`--riders` with `--mine`, `--post` or `--home` is a usage error.

```text
coor digest --riders of NeoTech/Camcraft for mkinney at 2026-12-20T18:00:00Z (rules: built-in Camcraft profile; read-only)
Not the merge check: the merger reads each condition again. Read: merge loop conditions 1 to 5, the "do not ride" list and the stacked rule, on each exact head. Not read: condition 6.
RIDER 5831 c0bc61782fc91c55a11a77ee46ed5677c60872e4
#5840 4ebf175a3540 2 reviews 0/1 at head (also fails: 4)
#5852 9a1f0c3b77d2 ride base side/kernel is not main
riders: 1 · set riders-3f0c9a1e5b7d2c44
```

- **One line for each open PR of the author**, drafts too, in the order of
  the PR number. A rider has `RIDER <PR> <full head>`. Each other PR has its
  number, the first 12 characters of its head, the first condition that
  fails (`1` to `5`, or `ride` for a train rule) and the reason. `(also
  fails: ...)` names the other conditions that fail.
- **Fail closed.** A fact that cannot be read is a failed condition: `head
  not read`, `mergeable unknown`, `reviews and comments not read`, `label
  events not read`, `file list not read`, `stacked on #M (not read)`. A PR
  list, a collaborator list or an issue list that cannot be read stops the
  command with an error and exit code 1.
- **The conditions** (NeoTech/Camcraft `docs/process/merge.md`, "Merge loop
  conditions" and "Train riders"):

  | Condition | The PR passes when |
  | --- | --- |
  | `1` | it is open, is not a draft, GitHub gives `MERGEABLE`, and the head is a full commit id |
  | `2` | the counted reviews at the head are enough (`reviews`), no change request is open and no finding is open. The reader is that of the digest (see "Head and reviews" and "Findings") |
  | `3` | it has no wait label and no block label, and the label events show no void removal. A removal of a `maintainer_removes` label by an account other than the maintainer account is void. A removal of a `setter_removes` label needs the maintainer's merge line for the head, or a comment that names the label, after the label was set, with the `Agent:` id of the PR body. The comment counts only when an account other than the maintainer account set the label and the PR has no `Maintainer:` line |
  | `4` | a quick gate record for the head reads as green (below), and a `P1` PR has `p1_reviews` counted reviews of different agents at the head |
  | `5` | a safety PR has a review audit at the head: a record whose first line is `<!-- review-audit: <full head> -->`, with an `Agent:` id that is not the author agent and not the agent of a counted review. A `P1` PR with its two counted reviews needs no audit. A PR that waits for the maintainer has his `Maintainer:` line with a merge decision for the head. These PRs wait: a process PR with a `Loosened rules:` line, a change in `.github/`, an outside PR, a changed path of `word_paths`, and a PR whose hold label the maintainer account removed |
  | `ride` | its base is the `base` of the rules, it is not the fix of a red main (it links no open issue with `red_main_title` in its title, and no comment of such an issue names it), and each PR that its body names after `stacked_marker` is merged |

- **Records that count.** A review, an audit, a `Maintainer:` line, a quick
  gate record and a removal comment count only when GitHub lists them and no
  account other than their author edited them (GraphQL `editor`). A finding
  and a change request hold a PR also when they were edited.
- **The quick gate record.** It has one of two forms.
  1. The link of a workflow run in the PR body or in a comment of a
     collaborator. The run counts when its workflow file is `gate_workflow`,
     its title names `#<PR>` and the full head, and it is completed with the
     conclusion `success`.
  2. One line that names `gate_command` and the result, in the PR body or in
     a comment with an `Agent:` line. The line or the text names the full
     head. The line is green when it has a word of `gate_green_words`, or a
     word of `gate_red_words` after the count 0 (`0 failed`). A red word
     with a different count or with no count makes the line not green. An
     example:

     ```text
     Quick gate: `cargo xtask gate quick --base origin/main` on head <full head>: 148 steps, 0 failed, 0 stalled
     ```

  The PR body counts only with an `Agent:` line. A comment counts only from
  a collaborator, with an `Agent:` id that has no counted review of the head.
  A quoted line and a line in a code block are not read. An outside PR has no
  record that counts.
- **The set key.** The last line is `riders: <n> · set riders-<key>`. The
  key is the first 16 hex digits of the SHA-256 of the lines `<PR>:<full
  head>` (each with a line feed, in the order of the PR number). The order of
  the PRs does not change the key. A new head, a new rider or a lost rider
  gives a new key. With no rider the line is `riders: 0 · no set key`.
- **Send the set one time.** Send the ASK with the key as the retry key:

  ```text
  coor send --to <merge session> --nonce riders-<key> "ASK: riders <N>@<head> ... | recommend: ... | why"
  ```

  The broker stores a message one time for each pair of sender and retry
  key. A second send with the same key and the same text stores nothing. A
  second send with the same key and a different text is refused by `coor
  send` and is not stored. Thus keep the text the same for one set.
- **How long the broker keeps the key.** Not for good. The broker keeps the
  pair of sender and key while the message is in its log, and the log keeps
  a message for 14 days (`RETENTION_MS`, `worker/src/protocol.ts`; the
  lookup in `worker/src/log.ts`, `nonceRow`; `docs/protocol.md`, section 6).
  The pair is for one sender id on one channel. After 14 days, from a new
  agent id or on a different channel, the same key stores a new message.
  An agent that must not send a set two times after that keeps its own
  record of the keys that it sent.

The data of `--riders` is the `[riders]` table of the rules
([`schema/digest-camcraft.toml`](../schema/digest-camcraft.toml)). Rules
without that table cannot answer `--riders`: the command stops with an
error. The command gives no `note:` line for a `[riders]` value that is
weaker than the built-in value.

## Limits

The digest is a help for the maintainer, not the merge check. The merger
still reads each merge loop condition at GitHub before a merge.

Limits of `--riders`. Each one makes the command stricter than the merger,
or is a part that the merger reads and the command does not:

- The quick gate record has no fixed format in Camcraft. The command reads
  only the two forms above. A record in a different form (the command and
  the result on different lines, a table with no line that names the
  command, a record with no full head) gives `4 no quick gate record read as
  green at head`. A record line is read by its words: a step that a
  different line reports as skipped or failed is not seen.
- A head that follows a reviewed or gated head in class SAME, MECHANICAL or
  DELTA is not read as that head. Each record counts only for the exact
  head.
- The diff of a `.github/` change is not read: each such PR needs the
  maintainer's line. A new dependency cannot be read from the file list:
  each change of `Cargo.lock` needs his line.
- A removal of a hold label by the maintainer account needs his line for
  the current head, also when he removed the label before the head moved.
- A stacked PR is a rider only when each parent is merged. The case "the
  parent rides before it in the same train" is for the merger.
- The `PROCESS_VERSION` PR of a batch (no review, no quick gate) is not a
  rider here.
- The agent of a hold label is read from the PR body and the comments. A
  label event shows only an account.
- Not read: condition 6 (red main, post-merge runs, the batch size), the
  review level rows, the targeted heavy step of a `P1` PR, the caps of a
  train, the review slot holder of the broker, and `Fixes` lines in commit
  messages.
- The command makes about 6 GitHub calls for each open PR of the author.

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
