# 623: the loop releases the open ownership record of a left lease

Issue: #623. Decided by the workers alone (Autonomous Work Law). The first
version guessed more. Three review rounds of PR #624 found wrong guesses, so
the rule is now: when it is not sure, release nothing and say so in one line.

## Chosen

- When `coor agent run` releases a left lease `issue:<N>` or `file:pr/<N>`, it
  reads the comments of N with `gh` and posts one `Ownership released:`
  comment for each open record of this agent. The format comes from "Release
  and handoff" of `references/ownership.md` of the `issue-claims` skill in
  NeoTech/Camcraft.
- **Own record.** The `gh` login of the loop wrote it, it says
  `State: active`, and it is older than the stop. The `Agent:` line has the
  exact agent id. Only with no `Agent:` line, the last part of `Owner:` is the
  exact agent id. A list or a text in parentheses is not sure. Thus one record
  never matches two agents.
- **Already released.** An `Ownership released:` line with the comment id ends
  a record. A later comment that can be a release in other words stops the
  post, with a log line.
- **Text.** The final head is the PR head, or `unknown` on an issue. A failed
  read of the PR head is a failed release. `no verdict was posted` stays out
  when a later comment can be of this agent. The reason is a fixed text,
  because a pause reason can hold a local path.
- **Retry.** The entry goes to `record-release.json` before the lease release,
  so a kill does not lose it. It has the agent id, the repository, the login
  and the time of the stop. The loop learns the login at each round start,
  because a stop can have no network. When one of the first three changed, the
  retry posts nothing. The next round start tries one time, then a log line
  tells a person to post the release.
- **Time.** The login read has 2 seconds, and the other calls of one stop
  share 4 seconds. This includes the read of the output of `gh`.
- The time of the stop comes from the local clock. A clock that is behind can
  leave a record open. The retry runs before the next session, so a clock that
  is ahead finds no newer record of the loop.

## Dropped

- Point 3 of the issue: `coor digest --help-wanted` ends a reviewer record of
  an agent that is not seen for a set time. Camcraft's procedure says: "Age
  alone does not release a running review." The maintainer must decide it.
- The head and the result from later comments, and a match on an earlier part
  of `Owner:`. They were guesses.
- A retry with no `REPO` or no known login: nobody knows whose record it is.
- A hook for other loops. The log line of the issue (`released left lease ...
  rc=0`) comes from a loop outside this repository.
