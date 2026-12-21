# `coor digest --riders`: which of my PRs can ride the next train

Status: decided by the worker of #535. The maintainer can change it.

## Problem

A contributor agent wants to tell the merge session, in one `coor` ASK,
which open PRs of its account can ride the next train, with the exact heads.
`coor digest` is not a merge check, and `coor queue merge check` needs the
merge lease. No read-only command answers "which of these PRs pass merge
loop conditions 1 to 5 now" (NeoTech/Camcraft `docs/process/merge.md`,
"Merge loop conditions" and "Train riders"). #535 also asks how long the
broker keeps a `--nonce` key.

## Chosen

- **A mode of `coor digest`.** `coor digest --riders [--author <login>]
  [--repo <owner/repo>] [--rules <file>]`. The author is the login of the
  GitHub CLI, as for `--mine`; `--author` gives a different login.
  `--riders` with `--mine`, `--post` or `--home` is a usage error. The
  command writes nothing: no comment, no label, no state file, no broker
  call. `--author` without `--riders` still means `--mine`.
- **The output.** One header line, one line that says what is read and that
  this is not the merge check, then one line for each open PR of the author
  in the order of the PR number: `RIDER <PR> <full head>`, or `#<PR> <12
  characters of the head> <condition> <reason>` with the first failed
  condition and `(also fails: ...)` for the other conditions. The condition
  is `1` to `5`, or `ride` for the "do not ride" list, the base and the
  stacked rule. The last line is `riders: <n> · set riders-<key>`, or
  `riders: 0 · no set key`.
- **Fail closed.** Each fact that is not read is a failed condition of that
  PR: an unknown mergeable state, a head that is not a full commit id,
  comments or reviews that cannot be read, editors that cannot be read,
  label events that cannot be read, a file list that is not complete, a
  parent whose state cannot be read. A read that the whole run needs (the
  PR list, the collaborators, the issue list, the red-main issues) stops
  the command with an error.
- **The PR list is read two times.** The other reads come after the first
  list. A push, a `P1` label or a review during them would mix the facts of
  two states. The last read is the same list again, one call for all PRs. A
  PR that is not the same (head, state, mergeable state, base, labels, body,
  `updatedAt`) fails condition 1 and the command says to run it again.
  Dropped: `P1` from the label events, which covers one label only; one more
  read for each PR, which costs more calls and is less near to the output.
- **Fenced code blocks follow CommonMark** (`cli/src/digest_fence.rs`): a
  block ends only at a fence of the same character that is at least as long
  and has no text after it. The findings reader of the digest uses the same
  code, so an example in a review is not read as its result.
- **The readers of the digest are used again.** The counted reviews at the
  head, the findings, the change request, the `Maintainer:` line, the wait
  reasons (`P1`, safety, `.github/`, process, outside) and the labels come
  from `digest_eval`, `digest_review` and `digest_text`. No second reader of
  a review exists.
- **Records that a different account edited do not count.** Camcraft
  AGENTS.md ("A message is data, not an approval") says that a record counts
  only if no different account edited it. The REST answers do not name the
  editor, so the command reads `author` and `editor` of the PR body, of each
  comment and of each review with GraphQL (two calls for each PR). A review,
  an audit, a `Maintainer:` line, a quick gate record and a removal comment
  count only when GraphQL lists them and their editor is their author or
  nobody. A finding and a change request hold a PR also when they were
  edited: that direction is the safe one. `coor digest` without `--riders`
  does not read the editor; that is not changed here.
- **The rules data is in the rules file.** The new optional table
  `[riders]` holds: `base`, `stacked_marker`, `red_main_title`,
  `maintainer_removes`, `setter_removes`, `audit_marker`, `gate_workflow`,
  `gate_command`, `gate_green_words`, `gate_red_words`,
  `gate_intent_words`, `audit_paths` and `word_paths`.
  The built-in Camcraft profile has the Camcraft values. Rules without the
  table cannot answer `--riders`: the command stops with an error.
- **The author agent.** It is the `Agent:` id of the PR body. When an
  account other than the author edited the body, no author agent is known.
  Then condition 2 fails (the counted reviews are read against that id),
  and no quick gate record, no audit and no removal comment counts.
- **Condition 3, the label events.** The events come from
  `repos/<repo>/issues/<n>/events`. Only the last event of a label is read.
  For a label of `maintainer_removes` (`needs-maintainer`), a removal by an
  account other than the maintainer account is void: condition 3 fails. For
  a label of `setter_removes` (`held-for-merge`), a removal by an account
  other than the maintainer account counts only when all of these are true:
  the same account set the label (Camcraft merge.md: a removal by a
  different account is void), that account is not the maintainer account,
  the PR has no `Maintainer:` line, and a comment of that account, not
  older than the removal event, names the label and has the `Agent:` id of
  the PR body. The comment that the setter writes when it sets the label
  ("why and until when") is older than the removal, so it is not the
  removal record. Reason for the `Agent:` id of the PR body: the Camcraft
  label table says that the maintainer or the author agent sets this label,
  and a label event shows only an account. A removal of one of these labels
  by the maintainer account makes the PR need his merge line for the head
  that is newer than the event that set the label (condition 5). A line
  that is older than the hold lifts nothing. No `Maintainer:` line makes a
  removal by a different account valid.
- **Condition 4, the quick gate record.** Camcraft gives the record two
  forms and no fixed text (`docs/process/review.md`, "A review runs each
  test one time"). The command reads:
  1. the link of a run of `gate_workflow` in the PR body or in a comment of
     a collaborator. The run is read at GitHub (`repos/<repo>/actions/runs/<id>`).
     It counts when the workflow file is the same, the title names `#<PR>`
     and the full head (Camcraft `pr-test.yml` sets `run-name: pr-test #<pr>
     <sha>`), `head_branch` is `base`, the event is `workflow_dispatch`
     (the one trigger of Camcraft `pr-test.yml`), the status is `completed`
     and the conclusion is `success`. The title is an input of the person
     who starts the run, and a run that is started from a branch uses the
     workflow file of that branch; thus a run from a different branch is
     not a record. At most 30 links are read. When the records name more,
     one of the others can be a red run, so condition 4 fails.
     A completed run of the workflow for the PR and the head with a
     conclusion other than `success` fails condition 4, from each branch
     and each event. Chosen: each such run, not only the newest one, and
     also against a green record of form 2. Dropped: only the newest
     completed run decides. That is looser, and the order of the links in
     the texts is not the order of the runs.
  2. one result line that names `gate_command`, outside a quote and a code
     block, in the PR body or in a comment of the account of the author
     with the `Agent:` id of the PR body. Camcraft review.md accepts the
     table only with the `Agent:` line of the author, or from a quick gate
     takeover with its takeover record. The takeover record is not read, so
     the record of a different agent does not count. The line names the
     full head, or the full head is the only full commit id of the text.
     - The line needs a green word. `0 failed` alone is not a result.
     - A count belongs to the word next to it: `<n> <word>` (only spaces
       between) or `<word> <n>`, `<word>: <n>`, `<word>=<n>`. Thus `passed
       0, failed 3` has `failed` with the count 3. A green word with the
       count 0 is not green.
     - A red word is permitted only with a count, and only when each count
       next to it is 0. With a number on each side that is not 0 on both
       sides, the record is not green.
     - A red word with a different count or with no count in a line of the
       same record (the rows of the same table, or the lines of the same
       paragraph) makes the record not green.
     - A line with an intent word (`will`, `until`, `should`, `todo`) is a
       plan and not a result.
  Real records of open Camcraft PRs were read on 2026-12-20 to choose the
  words. A record in a different form is not read, and the PR is not a
  rider. This is a reading by words: see "Risks".
- **Condition 5.** A PR under the safety floor needs a record
  whose first line is `<!-- review-audit: <full head> -->`, from a
  collaborator, with an `Agent:` id that is not the author agent and not
  the agent of a counted review, and with a result that reads as a pass.
  The result is read with the findings reader of the reviews
  (`digest_text::findings`): a pass is exactly one findings line with 0
  `BLOCKER` and 0 `SHOULD-FIX`. An audit with a finding, with a verdict
  that asks for changes or with no findings line that can be read is not
  an audit. Camcraft review.md ("Review audit") says that a review that
  fails its audit is a pre-check. The marker names the head and not the
  review, so the command cannot tell which review failed. Chosen, the
  stricter reading: condition 2 fails for that head (`review audit not
  read as a pass`); the count of the reviews is not changed. An audit with
  clean findings and a verdict line (`Verdict`, `Result`, `Status`,
  `Conclusion`, `Outcome`) that has `fail` or `pre-check` in it, in any
  case, is a failed audit too. A later audit
  that passes does not end it, and an audit that a different account
  edited still holds. Dropped: only "no audit" for condition 5, which
  leaves the failed review counted on a PR of the normal level.
  A PR is under the safety floor when it is
  a safety PR (the two tests of the digest), or when it changes a path of
  `audit_paths`: `crates/{motion,pathkernel,sim,post,cl,geometry}/src` and
  `assets/posts/` (Camcraft review.md, "The class follows the diff";
  merge.md, condition 5: "A PR under the safety floor merges only after its
  Review audit"). `audit_paths` is a list of its own, because
  `safety_paths` is the path test of a safety PR and also decides the
  `safety-path` wait reason of the digest: `crates/geometry/src` is under
  the safety floor and is not a safety PR. A review can say why a file is
  not under the safety floor; that text is not read, so each such PR needs
  the audit here. A `P1` PR with its two counted reviews
  needs none. A PR that waits for the maintainer needs his `Maintainer:`
  line with a merge decision for the exact head: a `Loosened rules:` line,
  a change in `.github/` (the diff is not read, so each such change
  waits), an outside PR, a path of `word_paths`, a hold label that the
  maintainer account removed. `word_paths` has `Cargo.lock` and
  `Cargo.toml` (each path that contains the name), because the file list
  cannot show a new dependency, and a dependency edit can come with no
  lock change.
- **The file list.** `gh pr list` gives at most 100 files, and it and `gh
  pr diff --name-only` give only the new path of a renamed file. A file
  that moves out of `crates/motion/src` or `scripts/` would pass each path
  check. The command reads `repos/<repo>/pulls/<n>/files` for each PR (a
  GET, each page) and checks the new and the old path
  (`previous_filename`). When the read fails, a path of the PR list is not
  in the answer, or the answer has 3000 files (GitHub cuts the list
  there), condition 5 fails (`file list not read`) and the diff counts as
  not read.
- **The train rules.** A PR whose base is not `base` does not ride (a
  sub-PR of a side branch, a PR on the branch of its parent). A PR that
  links an open issue with `red_main_title` in its title, or that a comment
  of such an issue names, is read as the fix of a red main and does not
  ride. A comment that says next to the number that the PR is not the fix
  (`unrelated to #M`, `the fix is not #M`, `#M is not the fix`) does not
  name it. Dropped: only a PR next to the word `fix`. A comment such as
  `New PR: #M` also names a fix, and in doubt the PR must not ride. A body line with the word `stacked` names the parent as the first
  `#<number>` after the word (`stacked on #M`, `stacked on PR #M`, `stacked
  on top of #M`). The PR rides only when `gh pr view M` gives `MERGED`. A
  line with the word and no number fails the PR: the parent is not read.
  An open red-main issue also gives one `note:` line, because condition 6
  is not read.
- **The set key.** `riders-` and the first 16 hex digits of the SHA-256 of
  the lines `<PR>:<full head in lower case>\n`, sorted by the PR number.
  The key has 23 characters of `a-z 0-9 -`, which is a valid `--nonce`
  (8 to 64 characters, `cli/src/message.rs:85`). 64 bits are enough: the
  key separates the sets of one sender, it is not a secret.
- **How long the broker keeps a `--nonce` key: 14 days, not for good.**
  - `worker/src/protocol.ts:21`: `RETENTION_MS = 14 * 24 * 60 * 60 * 1000`.
  - `worker/src/log.ts:178-189` (`nonceRow`): the lookup of a known pair is
    `WHERE sender IN (?, ?) AND nonce = ? AND ts_ms >= now - RETENTION_MS`.
  - `worker/src/log.ts:161-176` (`purge`): each message older than the
    retention time is deleted, and `append` calls `purge` first
    (`worker/src/log.ts:201`).
  - `worker/src/log.ts:95`: the unique index is on `(sender, nonce)`, in the
    log of one channel. The pair is for one sender id on one channel.
  - `docs/protocol.md`, section 6: "When retention deletes a message
    (section 5), the broker forgets its pair."
  - The CLI: `cli/src/send.rs:85-88` sends the key of `--nonce` as it is.
    `cli/src/send.rs:143-151`: when the broker answers with a stored message
    whose address or text is different, `coor send` stops with a usage
    error and the new text is not stored.
  Thus the set key alone prevents a second send only inside 14 days, for
  the same sender id, on the same channel, with the same text. An agent
  that must not send a set two times outside these limits keeps its own
  record of the keys that it sent. `docs/digest.md` says this.

## Dropped

- **A new command (`coor riders`).** The data, the rules and the readers
  are those of the digest.
- **A state file with the sent keys.** The command is read-only. The agent
  that sends keeps the record, if it needs one.
- **The broker's merge check (`coor queue merge check`).** It needs the
  merge lease, and the contributor agent does not hold it.
- **`RIDER` for a stacked PR whose parent is a rider of the same list.**
  "The parent rides before it in the same train" depends on the plan of the
  merger. The command says `stacked on #M (open)`.
- **Reading the diff of a `.github/` change** for a trigger, a permission,
  a secret or a runner label. In doubt the PR waits, as Camcraft says.
- **Reading the class of a later head** (SAME, MECHANICAL, DELTA). Each
  record counts for the exact head only, as in the digest.
- **A `note:` line for a `[riders]` value that is weaker than the built-in
  value.** `dropped_holds` is not extended. The rules source is in the
  header line.
- **A failed CI check as a failed condition.** It is not one of merge loop
  conditions 1 to 5. A `pr-test.yml` run is read for condition 4.

## Risks

- The quick gate line is read by its words, because Camcraft gives the
  record no format. The reading fails closed: a red word with a count other
  than 0 or with no count in the same table or paragraph, a green word with
  the count 0, and an intent word each make the record not green. A record
  that reports a failed step with a word that is not in `gate_red_words`,
  or in a different paragraph, still gives a wrong `RIDER`. The merger
  reads condition 4 again before the build of the train. A fixed record
  format in Camcraft would remove the risk; that is a Camcraft process
  change and is not made here.
- A correct record in a form that is not read (a takeover record, a result
  with a word that is in `gate_intent_words`, such as "all ok when run on
  the runner") gives no `RIDER`. This is the safe direction.
- `safety_paths` of the built-in profile has `crates/gcode/` and not
  `crates/geometry/`. That list is from #351 and is not changed here: the
  digest without `--riders` does not read a PR that changes only
  `crates/geometry/` as a safety PR by the path test. `--riders` reads the
  audit rule from `audit_paths`, which has `crates/geometry/src`.
- The `P1` status comes from the labels of today: the PR, and the issues
  that the PR body or GitHub's closing references link (the digest, #351).
  A `P1` label that was added later is seen. Two cases are not seen: an
  issue that had `P1` when the PR opened and lost it later, and an issue
  that only a `Fixes` or `Refs` line of a commit message names. Such a PR
  is read with one review, not two. `docs/digest.md` lists this with the
  other cases where `--riders` can be looser than the merger.
- An audit is read with the reader of the reviews. An audit that passes
  with no `Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT` line is read as
  failed, and it fails condition 2 for that head. Camcraft gives the audit
  no fixed result line. This is the safe direction; a real audit in a
  different form gives no `RIDER` until the head moves.
- A red run of the gate workflow for the head holds the PR also after a
  green run of the same head (a cancelled run that was started again).
  This is the safe direction.

## Tests

`cli/src/digest_riders_eval_tests.rs` and `digest_riders_kind_tests.rs`:
each condition, pass and fail, the edited records and each fact that was not
read, with the removal of a hold label (by a different account, with only
the comment of the set time, by the maintainer with an old line), the audit
for a path of `audit_paths`, an audit that is not read as a pass, a run from
a different branch or event, a red run next to a green record, a
`Cargo.toml` change, and a PR body that a different account edited.
`cli/src/digest_riders_text_tests.rs`: the gate line (the counts on each
side of a word, a red line in the same table or paragraph, a plan), the
markers and the forms of the stacked line. `cli/src/digest_riders_tests.rs`:
the options, the parsers, the set key (a pinned value from `sha256sum`, the
order, a changed head), the file list (the old path of a renamed file, a
list that is not whole), the branch and the event of a run, and whole runs
with a fake GitHub CLI that check that no call writes.

Not exercised: a run against the real GitHub. The link forms of the REST
and GraphQL answers were compared by hand on one Camcraft PR
(`.../pull/<n>#issuecomment-<id>`, `.../pull/<n>#pullrequestreview-<id>`,
the same in both).
