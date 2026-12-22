# 537: a PAUSE file besides STOP for `coor agent run`

Issue: #537. The agent took each choice below alone. The maintainer can
overrule each entry.

## 537.1 One fixed file name: `PAUSE`

- **Status**: proposed.
- **Chosen**: `coor agent run` reads `<agent folder>/PAUSE` with the same
  effect as `STOP`: the running session ends normally, no new session
  starts, and the loop releases the leases that the agent holds, as for
  `STOP`. When the file is removed, rounds start again. `PAUSE` is a
  reserved name of the agent folder, so a repository named `pause` cannot
  be the clone folder.
- **Why**: one fixed name is enough for one outside pacer, and an operator
  can find it with `ls`. A pacer owns `PAUSE`, and the operator owns `STOP`,
  so neither removes the file of the other.
- **Dropped**: a list of names in `agent.env`. Nothing asks for a second
  pacer now, and #531 (pace settings for each agent) can move the pacing
  into coor later.

## 537.2 The status names the file and its first line

- **Status**: proposed.
- **Chosen**: the pause reason is `the PAUSE file: <first line> (<path>)`,
  or `the PAUSE file <path>` when the first line is empty. The first line
  is trimmed, each control character becomes a space, and it is cut at 200
  characters. The line comes before the path because the status text has a
  limit of 200 characters and a cut removes its end. The loop reads at
  most 4096 bytes, and only of a regular file: a FIFO, a folder or an
  unreadable file named `PAUSE` still pauses, with no line. A first line
  that holds a token is shown as `(the first line holds a token: not
  shown)`; the check reads the whole line before the cut, so a cut cannot
  leave a part of a token. A first line that does not end in the 4096
  bytes is shown as `(the first line is longer than 4096 bytes: not
  shown)`, because its unread part could hold the rest of a token. The loop checks the pause files and holds again
  after the preflight, because a preflight can take minutes. The loop log and the status show a change of the first line
  as a new pause.
- **Why**: the issue asks that `coor status` names the file and its first
  line. A token in the line is hidden as for each status and log text.
- **Dropped**: the first line of `STOP` in the status. `STOP` stays as
  before (`the STOP file <path>`), as the issue asks.

## 537.3 STOP comes first

- **Status**: proposed.
- **Chosen**: when both files exist, the reason is the `STOP` file. The
  `coor agent soak` check of "the STOP file exists now" does not change: a
  pause of the pacer shows as a `pause:` line in the window, as each pause
  does.
- **Why**: the operator's stop is the stronger signal. A pacer that removes
  `PAUSE` does not resume an agent that the operator stopped.
