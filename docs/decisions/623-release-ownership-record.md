# 623: the loop releases the open ownership record of a left lease

Issue: #623. Decided by the worker alone (Autonomous Work Law).

## Chosen

- `coor agent run` releases the ownership record. When the loop releases
  a left lease `issue:<N>` or `file:pr/<N>`, it reads the comments of N with
  `gh` and posts one `Ownership released:` comment for each open record of
  this agent. The format comes from the "Release and handoff" section of
  `references/ownership.md` of the `issue-claims` skill in NeoTech/Camcraft.
- The loop releases only its own records. Three checks must all pass: the
  `gh` login of the loop wrote the comment, `Owner:` names the agent id, and
  the record says `State: active`. When a later comment releases the record,
  it is closed. That comment can come from the owner, a person or an earlier
  run. A different agent on the same login, or a
  different login with the same id, is never touched.
- `Owner:` is `<login> / <session> / <worker>`. The worker part can be the
  agent id. Agents also write `<login> / <agent id> / <agent id>-<task>`, as
  in the three records of the issue. The session part counts only when the
  `Agent:` line of the record names the agent id, or, with no such line, when
  the worker part starts with `<agent id>-`. Thus `bot / w1 / w2` is the
  record of w2, not of w1.
- These texts release a record: `Ownership released: <record URL>`; also
  `Release of <record URL>` or `Ownership release: ... <record URL>` in a
  comment with a `...-release` marker or `State: released`; and a comment of
  this agent with the release marker of the role and no release line.
- The loop never posts twice. Each run reads the thread before it posts.
  The answer of a post can get lost after the post arrived, and the retry
  then finds the release and posts nothing.
- A retry covers only the records of its stop. The first read of the thread
  saves the URLs of the open records in the entry. When the first read
  failed, the entry has only the time of the stop, and the retry covers the
  records that GitHub created before the second of the stop. The times have
  whole seconds, so a record of the same second can be older or newer. The
  loop does not release it, and a log line names it for a person. The time
  of the stop comes from the local clock. A clock that is wrong moves this
  bound by its error.
- A kept entry has the agent id, the repository and the GitHub login of its
  stop, because the settings of the agent folder can change before the
  retry. When one of them is different, the retry posts nothing, and a log
  line tells a person to post the release. With no `REPO` at the stop, the
  entry names the channel: `coor agent init` uses the channel as the default
  of `REPO`. When the login was not read at the stop, the entry has no login,
  and the retry checks only the agent id and the repository.
- The entry goes to the file before the first lease is released. After a kill
  at any later moment, the next start still finds it. After success the
  entry is removed.
- A stop never waits long. All GitHub calls of one stop share a limit of
  6 seconds, and each call gets only the time that is left.
  The limit includes the read of the output: a process that `gh` started can
  keep the output open after `gh` ended.
- The reason is fixed text: `session ended`, `the loop ended`, `a HOLD`,
  `a FREEZE`, `the STOP file of the agent` or `the PAUSE file of the agent,
  for example a budget stop`. A pause reason can hold a local path or the
  free text of a PAUSE file. That text must not go to GitHub.
- The `Result:` line says `no verdict was posted` for a reviewer record. When
  this agent wrote a later comment, the line says that the later comment
  holds any result, because that comment can be the verdict. For a writer
  record, the line says that the saved work is on the branch.
- A later comment is of this agent when its `Owner:` line names the agent id
  as the worker, or when the first word of its `Agent:` line is the agent id,
  or when it has no such line and names the URL of the record. Thus
  `Agent: w2 (covering w1)` is a comment of w2. In an `Owner:` line, a text
  in parentheses does not count.
  A comment that names a different agent on the same login gives no head and
  no result. A comment that names no agent and no record is unclear: the
  release then does not say `no verdict was posted`, and a head in that
  comment makes the final head `unknown`.
- `Final head` is the PR head. A failed read of the PR head is a failed
  release: the head in the record can be old. When N is an issue, the final
  head is the last full SHA that this agent named in the record or after it,
  or `unknown`.
- A failed release (no network, no login, no `REPO`, the time limit) gives one log line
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
