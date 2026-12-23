# 623: the loop releases the open ownership record of a left lease

Issue: #623. Decided by the worker alone (Autonomous Work Law).

## Chosen

- `coor agent run` releases the ownership record. When the loop releases
  a left lease `issue:<N>` or `file:pr/<N>`, it reads the comments of N with
  `gh` and posts one `Ownership released:` comment for each open record of
  this agent. The format comes from the "Release and handoff" section of
  `references/ownership.md` of the `issue-claims` skill in NeoTech/Camcraft.
- The loop releases only its own records. Three checks must all pass: the
  `gh` login of the loop wrote the comment, the worker part of `Owner:` (the
  text after the last `/`) is the agent id, and the record says
  `State: active`. When any later comment has `Ownership released: <record
  URL>`, the record is closed. That comment can come from the owner, a
  person or an earlier run. A different agent on the same login, or a
  different login with the same id, is never touched.
- The loop never posts twice. Each run reads the thread before it posts.
  The answer of a post can get lost after the post arrived, and the retry
  then finds the release and posts nothing.
- A stop never waits long. All GitHub calls of one stop share a limit of
  6 seconds, and each call gets only the time that is left.
- The reason is fixed text: `session ended`, `the loop ended`, `a HOLD`,
  `a FREEZE`, `the STOP file of the agent` or `the PAUSE file of the agent,
  for example a budget stop`. A pause reason can hold a local path or the
  free text of a PAUSE file. That text must not go to GitHub.
- The `Result:` line says `no verdict was posted` for a reviewer record. When
  this agent wrote a later comment, the line says that the later comment
  holds any result, because that comment can be the verdict. For a writer
  record, the line says that the saved work is on the branch.
- `Final head` is the PR head. When N is an issue, it is the last full SHA
  that this agent named in the record or after it, or `unknown`.
- A failed release (no network, no login, the time limit) gives one log line
  and an entry in `record-release.json` in the agent folder. The next round
  start tries one more time, as the issue asks. After a second failure, the
  loop writes a log line that tells a person to post the release.

## Dropped

- Point 3 of the issue: `coor digest --help-wanted` ends a reviewer record
  of an agent that is not seen for a set time. Camcraft's ownership
  procedure says: "Age alone does not release a running review." A time
  limit would change that rule. The maintainer must decide it. This change
  does not include it.
- A retry with no limit. The issue asks for one more try. More tries would
  repeat the same log line at each round.
- A hook for other loops. The log line of the issue (`released left lease
  ... rc=0`) is not from coor: it comes from a loop outside this repository.
  Such a loop can do the same steps itself, or ask for a coor command in a
  new issue.
