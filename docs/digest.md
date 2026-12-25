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
A posted digest, a line in a fenced code block or a `>` quote, and a line
that still holds `<decision>` or `<his words>` are never read as his word.
A merge line that can be an example is not read either: a line indented
by 4 columns or more, and each line of a text whose blocks are not clear
(see "Unclear blocks"). A line with a different decision in such a place
still holds the PR.
Drafts are not listed.

### Unclear blocks

The readers of `coor digest` and `--riders` read only one block form: a
fence (```` ``` ```` or `~~~`) at the left edge, with an end fence at the
left edge. A text is unclear when it has a fence in a list item, in a
quote or after an indent, an end fence with an indent or with white space
other than spaces and tabs after it, a fence with no end, a tab in the
indent or the marks of a line (outside a block), an HTML comment over more
than one line, or a carriage return with no line feed after it. The CommonMark rules for these
forms are long, and a small error can hide a fail or show an example as a
word (#616). An unclear text gives no clean findings (`findings unreadable
(unclear Markdown blocks)`), no merge word and no green quick gate record.
Its holds, blockers and fail verdicts are read from each line, also from
the lines in a block. A carriage return alone also starts a line there.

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

## GitHub requests and the cache

Many agents on one computer share one GitHub account and its limit of
requests for each hour. So `coor digest` reads only what changed
(NeoTech/agent-swarm#634). What it lists does not depend on the cache.

- **The number.** A line on stderr is `coor digest: GitHub requests: <n>`, in
  each mode, also with `--json`.
- **What belongs to one head.** The diff and the file list of a PR are kept
  by repository, PR, full head SHA and base branch. A PR with the same head
  costs no diff request.
- **What changes.** One GraphQL query reads 100 open PRs, with labels, checks
  and merge state. The comments, reviews and commits are read again only for
  a PR whose head, base, `updatedAt`, comments or reviews changed, up to 20
  PRs in one request.
- **Age.** An answer that can change is at most 60 seconds old. `--take`
  reads the chosen PR at GitHub before it takes the lease. When the PR
  changed, it reads the list again. `--riders` reads its second list at GitHub.
  `--mine` uses no cache.
- **A rate limit.** The command stops at once, exits 1 and prints one line
  with no list. It does not try again:

  ```text
  GitHub rate limit: the 5000 GraphQL points of this account ran out; it resets at 2026-12-24T15:17:34Z, in 17 min. No list is shown (GitHub requests: 3)
  ```

- **The folder.** `COOR_CACHE_DIR` (a full path), or `coor` in the cache
  folder of the user: `$XDG_CACHE_HOME` or `~/.cache` on Linux,
  `~/Library/Caches` on macOS, `%LOCALAPPDATA%\coor\cache` on Windows. The
  files have the text of PRs, also of private repositories: on Linux and
  macOS only the user can open them (folders 0700, files 0600). They hold no
  token. Files older than 14 days go, and the oldest files above 256 MB. You
  can delete the folder at any time.
- **Without the cache.** A file that is broken is read again. When the folder
  cannot be written (for example in a sandbox), one line on stderr says so,
  and the command reads GitHub. A program in `COOR_GH` that does not know the
  GraphQL query gets the calls of before, with no cache.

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
  `COOR_HOME`, then `~/.coor`), or in its `state` folder when it has one
  (a codex agent of `coor agent run`), one entry for each repository and author.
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
coor digest --riders --author <login>       # the PRs of this login
coor digest --riders --all-authors          # the open PRs of each author
coor digest --riders --repo owner/repo --rules digest.toml
```

`--riders` with `--mine`, `--post` or `--home` is a usage error.
`--all-authors` (#590) reads the open PRs of each author in one run, outside
PRs too, with the same conditions. The set key is then the key of all riders.
It needs `--riders`, and it takes no `--author`.

```text
coor digest --riders of NeoTech/Camcraft for <login> at 2026-12-20T18:00:00Z (rules: built-in Camcraft profile; read-only)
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
  events not read`, `file list not read`, `author agent not read`, `stacked
  on #M (not read)`, `stacked: the parent is not read`, `a workflow run
  that a record names was not read`. The PR list is read again as the last
  read. A PR whose head, state, mergeable state, base, labels, body or last
  activity is not the same as in the first list fails condition 1: `changed
  during the read (<what>); run the command again`. A linked issue that cannot be read
  counts as `P1` (two reviews), but it does not replace the audit of
  condition 5. A PR
  list, a collaborator list or an issue list that cannot be read stops the
  command with an error and exit code 1. A search for the issues of a red
  main that gives 100 issues, the limit, stops it too: the list can be cut.
- **The conditions** (NeoTech/Camcraft `docs/process/merge.md`, "Merge loop
  conditions" and "Train riders"):

  | Condition | The PR passes when |
  | --- | --- |
  | `1` | it is open, is not a draft, GitHub gives `MERGEABLE`, and the head is a full commit id |
  | `2` | the counted reviews at the head are enough (`reviews`), no change request is open, no finding is open and no review audit of the head fails (see "The review audit"). The reader is that of the digest (see "Head and reviews" and "Findings"). No account other than the author edited the PR body (see "The author agent") |
  | `3` | it has no wait label and no block label, and the label events show no void removal (see "A removed hold label"). The label events are read after the PR list: a hold label whose last event is an addition fails also when the PR list does not show it (`label <name> (added after the PR list)`) |
  | `4` | a quick gate record for the head reads as green (below), and a `P1` PR has `p1_reviews` counted reviews of different agents at the head |
  | `5` | a PR under the safety floor has a review audit at the head: a record whose first line is `<!-- review-audit: <full head> -->`, with an `Agent:` id that is not the author agent and not the agent of a counted review, and with a result that reads as a pass (see "The review audit"). A PR is under the safety floor when it is a safety PR of the digest (`safety-path`, `safety-word`, a diff that was not read) or when it changes a path of `audit_paths`. A `P1` PR with its two counted reviews needs no audit, when the `P1` label was read on the PR or on a linked issue. A PR that waits for the maintainer has his `Maintainer:` line with a merge decision for the head. These PRs wait: a process PR with a `Loosened rules:` line, a change in `.github/`, an outside PR, a changed path of `word_paths`, and a PR whose hold label the maintainer account removed |
  | `ride` | its base is the `base` of the rules, it is not the fix of a red main (it links no open issue with `red_main_title` in its title, and neither the body nor a comment of such an issue names it; a text that says that it is not the fix, such as `unrelated to #12` or `#12 is not the fix`, does not count; `#12 is not a rider` does not say that), and each parent of a stacked PR is merged. A body line with the word of `stacked_marker` names each `#<number>` after the word, up to the end of the sentence (a `.`, `;`, `!` or `?` before a space or the end of the line; the period of `../pull/12` does not end it), as a parent (`stacked on #12`, `stacked on PR #12`, `Stacked on top of #12`, `Stacked on #12 and #13`, `Stacked on [#12](../pull/12) and #13`). A line with the word and no number gives `stacked: the parent is not read` |

- **Records that count.** A review, an audit, a `Maintainer:` line, a quick
  gate record and a removal comment count only when GitHub lists them and no
  account other than their author edited them (GraphQL `editor`). A finding
  and a change request hold a PR also when they were edited.
- **The author agent.** It is the `Agent:` id of the PR body. When an account
  other than the author edited the PR body, no author agent is known:
  condition 2 fails (`author agent not read`), and no quick gate record, no
  audit and no removal comment counts.
- **The review audit.** An audit is a review or a comment of a collaborator
  whose first line is `<!-- review-audit: <full head> -->`. Its result is
  read with the findings reader of the reviews (see "Findings"). It is a
  pass only with exactly one findings line with no blocker and no
  should-fix finding:

  ```text
  Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT
  ```

  Each other audit of the head is not a pass: a `BLOCKER` or a `SHOULD-FIX`
  finding, a verdict that asks for changes, no findings line that can be
  read, or a verdict line that says fail or pre-check. That is a line
  outside a quote and a code block that starts with `Verdict`, `Result`,
  `Status`, `Conclusion` or `Outcome` (after list, number, heading and
  emphasis marks, also nested: `+ 1. Verdict: FAIL`) and has `fail` or `pre-check` in it, in any case: `Verdict: FAIL`,
  `Result: the review is a pre-check`. Such an audit is no audit for
  condition 5. A review that fails its audit is a pre-check, and the marker
  names the head, not the review. Thus condition 2 fails for that head:
  `review audit not read as a pass: <why> <link>`. The count of the reviews
  (`reviews n/m`) is not changed. A later audit that
  passes does not end this, and an audit that a different account edited
  still holds. Only a new head ends it.
- **The file list.** The files of each PR come from
  `repos/<repo>/pulls/<n>/files` (a GET, each page). A renamed file is read
  with its new path and its old path, and each path check reads both. When
  that list cannot be read, is not whole (a path of the PR list is not in
  it) or has 3000 files (GitHub cuts it there), condition 5 fails: `file
  list not read`.
- **A removed hold label.** The command reads the last label event of each
  hold label. When that event is a removal:
  - A `maintainer_removes` label (`needs-maintainer`): a removal by an
    account other than the maintainer account is void. After a removal by
    the maintainer account, the PR needs his merge line for the head, newer
    than the label (condition 5).
  - A `setter_removes` label (`held-for-merge`): after a removal by the
    maintainer account, the PR needs his merge line for the head, newer
    than the label. A removal by a different account counts only when all
    of these are true: the same account set the label, that account is not
    the maintainer account, the PR has no `Maintainer:` line, and a comment
    of that account names the label, is not older than the removal event,
    and has the `Agent:` id of the PR body. The comment that set the label
    is older than the removal and does not count. Each other removal is
    void (`removal of held-for-merge by <login> is void`). Thus write the
    removal comment after you remove the label.
- **The quick gate record.** It has one of two forms.
  1. The link of a workflow run in the PR body or in a comment of a
     collaborator. The run counts when its workflow file is `gate_workflow`,
     its title names `#<PR>` and the full head, its branch (`head_branch`)
     is the `base` of the rules, its event is `workflow_dispatch`, and it is
     completed with the conclusion `success`. A run that was started from a
     different branch can use a changed workflow file and does not count.
     A completed run of `gate_workflow` for the PR and the head with a
     different conclusion (from each branch) fails condition 4: `a quick
     gate run at head is not green`. A green run or a record of form 2 for
     the same head does not lift it. A named run that cannot be read can be
     a red run: it fails condition 4 also next to a green record. A link
     in a text that a different account edited is no record: a green run
     that only such a text names does not count, but a run that is not
     green still fails condition 4.
  2. One result line of the author agent that names `gate_command`: in the
     PR body, or in a comment of the account of the author with the `Agent:`
     id of the PR body. The line names the full head, or the full head is
     the only full commit id of the text. In the second case, a line outside
     a quote (also a quote in a list item, `- > head ...`) and a code block
     (fenced, or indented by 4 columns or more) names the head, and the gate line names no
     different commit by a short id (`passed on 4ebf175a`). An example:

     ```text
     Quick gate: `cargo xtask gate quick --base origin/main` on head <full head>: 148 steps ok, 0 failed, 0 stalled
     ```

     - The line needs a word of `gate_green_words` (`ok`, `green`, `pass`,
       `passed`). `0 failed` alone is not a result.
     - A count is the number next to a word: `<n> <word>` with only spaces
       between, or `<word> <n>`, `<word>: <n>`, `<word>=<n>`. A number after
       a comma or a table bar is the count of a different word. In `passed
       0, failed 3` the count of `failed` is 3.
     - A green word whose count is 0 (`passed 0`) is not green.
     - A word of `gate_red_words` is permitted only with a count, and only
       when each count next to it is 0 (`0 failed`, `failed: 0`). A red word
       with a different count or with no count makes the record not green.
       This is read in the result line and in each line of the same record:
       the rows of the same table, or the lines of the same paragraph (up
       to an empty line). A `FAIL` row below an `ok` row fails the record.
     - A line with a word of `gate_intent_words` (`will`, `until`, `should`,
       `todo`) is a plan, not a result.

  A quoted line and a line in a code block are not read. A result line
  indented by 4 columns or more (a tab is 4) can be an indented code block:
  it is an example, not a record. A red word on such a line of the same
  record still fails the record. A text whose blocks are not clear (see
  "Unclear blocks") is no record, and an audit in such a text is not a
  pass. An outside PR has
  no record that counts. The record of a quick gate takeover (the gate of a
  different agent) is not read: after a takeover, use form 1, or the PR is
  not a rider here.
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

## `--help-wanted`: PRs of other agents needing help

An agent asks which open, non-draft PRs of other agents need help
(NeoTech/agent-swarm#529). With an agent id, a PR of a different agent of the
same account is listed too:

```text
coor digest --help-wanted --agent uma-agy
coor digest --help-wanted --kind takeover --idle-min 1 --idle-max 48 --json
coor digest --help-wanted --take
coor digest --help-wanted --take --capacity review-only --skip 51,52
coor digest --help-wanted --refuse 51 --reason "I wrote a commit of it"
```

Each eligible PR is sorted by its front class, then priority, then help
kind (`audit`, `review`, `takeover`), then age. The front classes are, in
this order (#588): the fix of a red main (the body or a comment of an open
issue with the `red_main_title` of the rules calls the PR the fix, such as
`the fix is #12` or `#12 fixes it`; a text that only names the PR is not
enough (#590), and a `Fixes #N` line in the PR is not enough), then the
release list (the PR, or an open issue that it links, has a label of
`release_labels`; who set the label is not read). The linked number must be
an issue, not a PR: `gh issue view` also answers for a PR, and a linked open
PR with the label does not count (#600). A closed issue with the label does
not count, and an issue whose state was not read does not count. The
reason of such an entry starts with `fix of a red main;` or `release list;`.
The reason of a `review` entry names the newest old head with a clean review
(`clean review at old head <sha>: classify the later commits first`): the
review can still be valid, or the later commits can need only a delta
review. The kinds are:

- **`audit`**: has the needed counted reviews (`p1_reviews` or `reviews`), is
  not a `P1` with two counted reviews, and has no valid
  `<!-- review-audit: <full head> -->` on its current head from an
  independent collaborator. The auditor is not the author and not a counted
  reviewer (by agent id, or by account when the PR has no `Agent:` line). An
  audit with a `BLOCKER` line or a failed `Verdict` line (also after a list
  prefix such as `-` or `1.`) does not clear the PR. `Verdict: rejected` and
  `Verdict: not a pass` are failed verdicts too. A negated word does not
  fail the verdict (`Verdict: pass, no changes requested`), and `changes`
  with a negation right after it does not (`This audit changes no label`).
  With `audit_safety_only = true` in the rules (the built-in profile has
  it, #588), only a PR under the safety floor is listed: a hit of
  `safety_paths`, of `safety_words` or of `audit_paths` of `[riders]`, or a
  diff that could not be read. The diffs are read only when the kinds
  include `audit`.
- **`review`**: clean state (not conflicting, no `block_labels`, no open change
  request or current-head blocker) with fewer counted reviews on the current
  head than `needed`.
- **`takeover`**: `CONFLICTING` or carries a `block_labels` label, not on a
  `release/*` branch, and author activity (the latest of the last commit, the
  last author comment and the opening of the PR) has been idle between `N`
  and `M` hours (`--idle-min` / rules `takeover_idle_min_hours`, default
  `1`, and `--idle-max` / `takeover_idle_max_hours`).

`idle_hours` of the JSON output has a different source for each kind (#598).
It is always the time since the latest of three times: the last comment of
the author, the opening of the PR, and this third time:

- **`takeover`**: the last commit. When the commits could not be read, it is
  the last update of the PR (`updatedAt`), and the output has the line
  `note: the commits of #N could not be read; its idle time is from its last
  update`. A label or a comment of any agent moves that time, so the PR can
  be missing in the list.
- **`review`** and **`audit`**: the last update of the PR. The commits of
  such a PR are not read.

With `--json`, `--jq` and `--take`, each `note:` line goes to stderr
(`coor digest: note: ...`), and stdout does not change.

Two settings of the rules file change what counts as a review (#601). Both
are `false` when the file does not have them: the list is then as before.
The built-in Camcraft profile has both `true`, because they are rules of
that repository.

- **`outside_reviews = true`**: a record with the review marker of an
  account without push access (a contributor) is read as the record of a
  collaborator. Its clean review counts, and its blocker or change request
  holds the PR (the PR is then not a `review` entry). Such a record is read
  only when each of these is true: its account is not the account of the PR
  author; GitHub lists it and no different account edited it; and its
  findings line can be read. Each other such record is not read, as before.
  The editors need one more read (GraphQL `editor`), only for a PR that has
  such a record; it is tried two times, and a read that fails means that the
  records of contributors on that PR are not read. An audit counts only from
  a collaborator, with or without this setting.
- **`failed_audit_voids_review = true`**: when the newest audit of the head
  failed, each counted review of the head that is not newer than that audit
  does not count. The PR is then a `review` entry, and its reason ends with
  `a review failed its audit: a new counted review is needed`. An audit that
  passes later ends the failed one. A review that is newer than the failed
  audit counts, also from the agent whose older review failed it. Without the setting, such a PR is an
  `audit` entry (`counted review by <agent> without audit`).

`coor digest --riders` does not read these two settings.

Two more settings let a repository want its reviews from another vendor
than the writer (#622). Both are off when the rules file does not have them,
and the built-in Camcraft profile does not have them: its list does not
change. A `coor` of an older version stops with `unknown field` when the
rules file has one of them, so update each client before you set them.

- **The vendor of an agent** is read from its first `Agent:` line: the first
  word after the first `·` when it is a known vendor word
  (`Agent: rock-jay · Claude`), else the first word in parentheses that is
  one (`Agent: m5 triage job (Claude), independent`). The known words, in
  any case, are `claude`, `anthropic` (Claude), `codex`, `openai`, `gpt`,
  `chatgpt` (Codex), `gemini`, `google` (Gemini), `grok`, `xai` (Grok),
  `mistral`, `qwen`, `deepseek` and `kimi`. A word ends at the first
  character that is not a letter or a digit (`Claude (claude-opus-5-6)`,
  `Codex,`). Each other line has no known vendor: an account after the `·`
  (`Agent: egg-mk · mkinney`) is no vendor, and a vendor word in the id
  (`review-job-codex`) is not read. Such lines stay valid.
- **`other_vendor_reviews = true`**: a review counts only when the vendor of
  the review and the vendor of the PR text are both known and differ. A PR
  whose text names no vendor can then get no counted review; its reason
  says `the PR text names no vendor of the writer`. When a review does not
  count for this reason, the reason of the `review` entry names how many.
  An agent can correct its record: a new record at the same head that names
  the vendor counts. Until then the agent does not get the PR again, and a
  `note:` line tells it to post the record again.
- **`other_vendor_wait_hours = <h>`** (only with `other_vendor_reviews`,
  0 to 87600): when `<h>` hours passed since the newer of the opening and
  the last commit of the PR, a review of the writer's vendor counts too. A
  review of an unknown vendor still does not count. The time of the last
  commit needs one read for each PR; when it fails, the wait is not over
  and a `note:` line names the PR.
- **`--vendor <name>`** names the vendor of the caller (one known word).
  With `other_vendor_reviews`, `--take` skips each `review` entry whose
  review by the caller would not count. Without `--vendor`, `--take` then
  gives no `review` entry (only an audit or a takeover), and a `note:` line
  says why. The list without `--take` is filtered the same way only when
  `--vendor` is given. A `note:` line names each PR that is skipped
  because its text names no vendor of the writer. The answer of `--take`
  has `author_agent` and `author_vendor` (the writer's vendor, `null` when
  not known).

Each run of `--help-wanted` writes a `note:` line for a PR whose text has
no `Agent:` line and that has a review from the account of its author: such
a review is read as the author's own and does not count; a review from a
different account does (#622).

Four more points decide what the caller gets (#590):

- **A writer of the PR.** An agent that wrote a commit of a PR is not
  independent, so it gets no `review` entry and no `audit` entry of that PR.
  Two sources are read: a comment of a collaborator on the PR with
  `<!-- ownership: writer -->` or `<!-- ownership: takeover -->` whose
  `Owner:` or `Agent:` line names the caller (also a released record), and an
  `Agent: <id>` line in a commit message of the PR. A `takeover` entry stays:
  a writer can continue its work. The commit messages need one read for each
  `review` and `audit` entry, and only when the agent id of the caller is
  known. When that read fails, the entry is not listed, and a `note:` line
  names the PR. A commit with no `Agent:` line, a commit after the first 250
  of a PR (GitHub lists no more), and a writer record that is only on the
  issue, are not seen: refuse such a PR with `--refuse`.
- **`--skip <PR[,PR]>`** leaves these PRs out of the list and of `--take`.
- **`--capacity <level>`** is what the host of the caller can take. `none`
  lists nothing. `review-only` (no local build) lists only the kind `review`:
  an audit runs a test of the review again, and a takeover runs a gate.
  `one-build` and `full` list each kind, as without the option. coor does not
  read the level from the channel: give the level that you declared. `--take`
  with a level that permits none of the asked kinds has exit code 5.
- **`--refuse <PR> --reason <text>`** gives a taken PR back. It releases the
  `file:pr/<PR>` lease of the caller (by its `lease_id`) with the reason.
  The broker writes the one channel line of the release, with the reason:
  `uma-agy released file:pr/51 (<reason>)`. coor sends no second line.
  The caller is the agent of the broker token. When it holds no such lease,
  nothing is released, and the exit code is 4. When a different run
  released the lease after this run read it, the exit code is 4 too. A
  broker older than 0.1.19 cannot release by `lease_id`: `--refuse` then
  releases nothing (a release by key could end a newer lease of the key).
  When the first try fails and a retry finds no lease, coor reads the log:
  only the release line of that `lease_id` with the reason makes it a done
  refusal. The
  next `--take` can give the same PR again: add the PR to `--skip`.

Skip and hold rules come from `.coor/digest.toml` or the built-in profile
(`skip_labels`, `wait_labels`, `merge_decisions`). Passing `--agent` /
`--account` excludes the caller's own PRs and own reviews to audit (by
account when no agent id is given). Without `--agent`, the agent id comes
from `--agent-id`, `COOR_AGENT_ID` or `agent_id` in `config.toml`. When
`--take` gets no agent id there and no `--account`, it asks the broker for
the agent id of the token, and it refuses (no lease) when the broker gives
none. An agent id does not match a PR with no `Agent:` line: give `--account`
also to exclude your own PRs of that kind. The priority shows the label of the rules. Passing `--take` checks live leases
and queue slots on the broker and takes `file:pr/<N>` (`--pr <N>`) on the
top free candidate (exit code 5 when none is free). On a broker with the
feature `take-start` the take has a start limit of 10 minutes (#589): the
lease ends then, whatever the heartbeat, unless the agent confirms the start
with `coor digest --help-wanted --started <PR>`. Confirm before you write
the owner record on the PR. Exit code 4 of `--started` means that the take
ended or that a different agent holds the PR: do not start, take again.
`--started` also fails (exit 1) when the answer is not the full lease of the
PR (with a lease id and a valid `expires_at`) or still has `start_limit`:
the lease can still end, so do not start. `--started` exits 3 when the
broker health does not list `take-start`. Like
`--take`, `--started` refuses a `--repo` that is not the channel. The
answer of `--take` has `start_limit` while the take is not confirmed. An
older broker gets no limit. `--take` reads the
repository of the channel: a `--repo` for another repository is refused
before any broker call. After each take, of each help kind, it reads the
leases again: when another claim on the PR (an `issue:<PR>` lease, a lease
with that `pr`, a queue entry) or, for a takeover, a lease on a linked issue
came in during the GitHub reads, it releases the PR lease and tries the next
candidate. When its own lease (the same `lease_id`) is not in that second
read, the lease is lost: it also tries the next candidate, and it does not
release the key. The release names the `lease_id`, so it cannot end the lease
of another agent that got the key in the meantime (#566). A claim of a different agent on the PR
that comes in later is refused: the broker does not give `issue:<N>`, or a
lease with `pr` `<N>`, while a different agent holds `file:pr/<N>` (#556).
The broker does not check a queue entry or a lease on a linked issue: such a
claim is not seen after that second read. A broker of an older version checks
only the key that it leases.

## Limits

The digest is a help for the maintainer, not the merge check. The merger
still reads each merge loop condition at GitHub before a merge.

### Limits of the digest without `--riders`

These limits are for `coor digest` and its `REVIEWED` mark. `--riders` reads
the quick gate record, the review audit and the label events (see above);
its limits are in the next section.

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

### Limits of `--riders`

**Where `--riders` can be looser than the merger.** A `RIDER` line can be
wrong in these cases. The merger reads each condition again:

- `P1` is read from the labels of today (the PR, and the issues that the PR
  body or GitHub's closing references link). An issue that had `P1` when the
  PR opened and lost it later is not seen, and `Fixes` and `Refs` lines in
  commit messages are not read. Such a PR is read with one review, not two.
- A process PR that the review found to loosen a rule, with no `Loosened
  rules:` line in its body, is not seen as a PR that waits.
- The quick gate record has no fixed format in Camcraft. The record line is
  read by its words. A failed or skipped step that the author reports in a
  different paragraph or a different table is not seen. A red word that is
  not in `gate_red_words` is not seen.
- A stacked PR whose body does not have the word of `stacked_marker` is not
  seen as stacked.
- The agent that set or removed a label is read from the PR body and the
  comments. A label event shows only an account.
- The labels of a linked issue and the body and the comments of a red-main
  issue are read one time. A change of them during the command is not seen.
- Not read: the review level rows (the evidence table of a review), the
  targeted heavy step of a `P1` PR, the review slot holder of the broker.
- Not read: condition 6 (a red main, the post-merge runs, the batch size)
  and the caps of a train. A rider is not a PR that can merge now.

**Where `--riders` is stricter than the merger.** A PR that the merger
accepts can fail here:

- A quick gate record in a different form gives `4 no quick gate record
  read as green at head`: the command and the result on different lines, a
  table with no row that names the command, a record with no full head, a
  record in the same paragraph as a line with a red word, the record of a
  quick gate takeover.
- A head that follows a reviewed or gated head in class SAME, MECHANICAL or
  DELTA is not read as that head. Each record counts only for the exact
  head.
- Each PR that changes a path of `audit_paths` needs the audit, also when
  its review says why the change is not under the safety floor.
- The diff of a `.github/` change is not read: each such PR needs the
  maintainer's line. A new dependency cannot be read from the file list:
  each change of `Cargo.lock` or of a `Cargo.toml` needs his line.
- An audit passes only with the findings line of a review (`Findings: 0
  BLOCKER, 0 SHOULD-FIX, 0 NIT`). An audit that passes in a different form
  is read as failed, and it fails condition 2 for that head.
- A red `pr-test.yml` run for the head fails condition 4 also when a later
  run of the same head is green (a run that was cancelled and started
  again). At most 30 run links are read. A PR that names more fails
  condition 4.
- A PR with activity during the command (a comment, a new label) is not a
  rider in that run. Run the command again.
- The body or a comment of a red-main issue that names a PR for a
  different reason,
  and does not say that the PR is not the fix, still holds that PR.
- A renamed file counts with its old path: a file that moves out of a path
  of `audit_paths`, `safety_paths` or `word_paths` still needs the audit or
  his line.
- A removal of a hold label by the maintainer account needs his line for
  the current head, also when he removed the label before the head moved.
- A removal comment that is older than its removal event does not count.
- A PR body that a different account edited makes the PR fail.
- A stacked PR is a rider only when each parent is merged. The case "the
  parent rides before it in the same train" is for the merger.
- The `PROCESS_VERSION` PR of a batch (no review, no quick gate) is not a
  rider here.

The command makes about 6 GitHub calls for each open PR of the author. With
`--all-authors` that is about 6 calls for each open PR of the repository.
