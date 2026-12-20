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
  `gate_command`, `gate_green_words`, `gate_red_words` and `word_paths`.
  The built-in Camcraft profile has the Camcraft values. Rules without the
  table cannot answer `--riders`: the command stops with an error.
- **Condition 3, the label events.** The events come from
  `repos/<repo>/issues/<n>/events`. For a label of `maintainer_removes`
  (`needs-maintainer`), a last event that is a removal by an account other
  than the maintainer account is void: condition 3 fails. A removal by the
  maintainer account makes the PR need his merge line for the head
  (condition 5). For a label of `setter_removes` (`held-for-merge`), a
  removal counts with his merge line for the head. Without that line it
  counts only when: an account other than the maintainer account set the
  label, the PR has no `Maintainer:` line, and a comment after the set event
  names the label and has the `Agent:` id of the PR body. Reason: the
  Camcraft label table says that the maintainer or the author agent sets
  this label, and a label event shows only an account.
- **Condition 4, the quick gate record.** Camcraft gives the record two
  forms and no fixed text (`docs/process/review.md`, "A review runs each
  test one time"). The command reads:
  1. the link of a run of `gate_workflow` in the PR body or in a comment of
     a collaborator. The run is read at GitHub (`repos/<repo>/actions/runs/<id>`).
     It counts when the workflow file is the same, the title names `#<PR>`
     and the full head (Camcraft `pr-test.yml` sets `run-name: pr-test #<pr>
     <sha>`), the status is `completed` and the conclusion is `success`.
     At most the 8 newest links are read.
  2. one line that names `gate_command` and its result, outside a quote and
     a code block, in the PR body (with its `Agent:` line) or in a comment
     of a collaborator with an `Agent:` id that has no counted review of
     the head (a quick gate takeover has such a line). The line names the
     full head, or the full head is the only full commit id of the text.
     The line is green with a green word, or with a red word after the
     count 0. A red word with a different count or with no count makes it
     not green.
  Real records of open Camcraft PRs were read on 2026-12-20 to choose the
  words. A record in a different form is not read, and the PR is not a
  rider. This is a reading by words: see "Risks".
- **Condition 5.** A safety PR (the two tests of the digest) needs a record
  whose first line is `<!-- review-audit: <full head> -->`, from a
  collaborator, with an `Agent:` id that is not the author agent and not
  the agent of a counted review. A `P1` PR with its two counted reviews
  needs none. A PR that waits for the maintainer needs his `Maintainer:`
  line with a merge decision for the exact head: a `Loosened rules:` line,
  a change in `.github/` (the diff is not read, so each such change
  waits), an outside PR, a path of `word_paths`, a hold label that the
  maintainer account removed. `word_paths` has `Cargo.lock`, because the
  file list cannot show a new dependency.
- **The train rules.** A PR whose base is not `base` does not ride (a
  sub-PR of a side branch, a PR on the branch of its parent). A PR that
  links an open issue with `red_main_title` in its title, or that a comment
  of such an issue names, is read as the fix of a red main and does not
  ride. A PR whose body has `stacked on #M` rides only when `gh pr view M`
  gives `MERGED`. An open red-main issue also gives one `note:` line,
  because condition 6 is not read.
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
  record no format. A line that reads as green while a different line of
  the same record reports a skipped or failed step gives a wrong `RIDER`.
  The effect is small: the merger reads condition 4 again before the build
  of the train. A fixed record format in Camcraft would remove the risk;
  that is a Camcraft process change and is not made here.
- `safety_paths` of the built-in profile has `crates/gcode/` and not
  `crates/geometry/`, which Camcraft `docs/process/review.md` ("The class
  follows the diff") names. That list is from #351 and is not changed here.
  A PR that changes only `crates/geometry/` is not read as a safety PR by
  the path test.

## Tests

`cli/src/digest_riders_eval_tests.rs` and `digest_riders_kind_tests.rs`:
each condition, pass and fail, the edited records and each fact that was not
read. `cli/src/digest_riders_tests.rs`: the options, the gate line, the
markers, the parsers, the set key (a pinned value from `sha256sum`, the
order, a changed head) and whole runs with a fake GitHub CLI that check that
no call writes.

Not exercised: a run against the real GitHub. The link forms of the REST
and GraphQL answers were compared by hand on one Camcraft PR
(`.../pull/<n>#issuecomment-<id>`, `.../pull/<n>#pullrequestreview-<id>`,
the same in both).
