# 330: coor agent run

Issue: NeoTech/agent-swarm#330 (part 2 of #328). Decided by the issue worker
`coor330-mkinney`. The maintainer accepted the scope of #328. The behaviour
follows the fleet loop of the account `mkinney` (the notes in #330 and #328).

## Chosen

- **The monitor is a thread.** `coor agent run` calls `monitor::run` in a
  thread of the same process. Its stdout lines come to the loop over a
  channel. The loop handles each line between its own steps, also while a
  session runs. When the process ends, the monitor ends with it. A different
  monitor on the folder is refused at the start (the cursor lock), and a
  second loop is refused by `loop.lock` in the agent folder.
- **A rendezvous channel.** The monitor sends a line only when the loop takes
  it, and moves its cursor after the send. A line that the loop did not take
  before an exit (or a SIGKILL) is read again after the restart. The loop
  takes the waiting lines once more before it exits.
- **The whole process group ends with each session.** Also after a normal
  exit: a build that a session left in the background must not run into the
  next round.
- **A failed round is a fast failure.** A session that cannot start or a
  record that cannot be written counts as a fast failure, not as an exit. A
  service restart would only fail again.
- **Two monitor options.** `skip_backlog`: a cursor that the stream refuses
  as more than 1000 messages behind jumps to the last 500 messages, with one
  line that names the skipped range. A plain `coor monitor` still pages
  through the whole backlog (#318). `no_status`: the monitor does not set
  `stopped` on a direct HOLD, because the loop does not stop on a plain HOLD.
  The loop reports the status by its own rules.
- **Who may stop the agent.** The broker writes `from` from the token, so
  each sender is known. Each sender can pause the agent with `HOLD all`,
  `HOLD #N` (its own work), `HOLD <agent id>` or `FREEZE`, as in the fleet
  listener. Only the same sender ends its hold (`GO`, `UNFREEZE`). A HOLD
  ends after 4 hours; a FREEZE stays until UNFREEZE. A person removes a stuck
  FREEZE with `holds.json` in the agent folder. A typed command (`hold`,
  `pause`, `go`, `resume`, `freeze`, `unfreeze`) counts as the same word with
  the scope `all`.
- **Capitals only.** A stop word counts only in capitals, as in the status
  rule of `coor monitor` (docs/protocol.md section 26).
- **Session commands next to the profiles of #286.** `cli/src/tool_session.rs`
  has the program, flags, sandbox folders, environment and result capture of
  each tool. The argv has the prompt, never a token. A session gets
  `COOR_HOME` of the agent and loses `COOR_WORKER_URL`, `COOR_CHANNEL`,
  `COOR_AGENT_ID` and the tool markers of the shell. grok and agy lose the
  API key variables (subscription login only).
- **Process group and SIGTERM.** Each session runs in its own process group.
  The time limit and SIGTERM send SIGTERM to the group, then SIGKILL after
  10 s. The signal handler uses the C `signal()` function through a small
  `extern "C"` block. This adds no crate. The kill uses the `kill` program,
  as the preflight usage check already does.
- **The prompt is in the skill.** The marked section of `SKILL.md`. The loop
  reads the skill file of the clone first, so a repository replaces the
  prompt with `coor skill install` and an edit.
- **Refusals.** A missing program, a missing login folder, a codex login
  without `auth.json`, a missing clone or token: at the start, exit 2 with
  the reason. In a later round (agent.env changed): the loop writes the
  reason to `STOP` and starts no session. So a broken tool never gives a
  loop of failures.
- **Fast failures.** 5 sessions in a row with less than 90 s and no `RESULT:`
  line write `STOP` with the reason. The idle sleep is the pause between
  them.
- **Leases.** The loop releases each lease of the agent before and after each
  session, at a pause and at the end. No session runs at those times, and the
  monitor heartbeat would keep a lease that a session left.
- **For #331.** The loop exits 0 on SIGTERM and on `--rounds`, 2 on a
  refusal at the start. A service can restart on failure and stop on exit 2.
  The unit needs a PATH that finds the tool and coor.

## Dropped

- **A separate listener process.** Two processes need a way to share the
  STOP state and to end together. One process has neither problem.
- **ACK messages to the sender of a stop word.** The status of the agent
  (`coor status`, the console) shows the pause. No message goes out for a
  message that comes in.
- **Trust lists (maintainer, coordinator) from a GitHub record.** They are
  specific to one fleet. The broker names each sender already.
- **A git fetch of the clone between rounds, the load gate and the usage
  limit file of the fleet loop.** The session follows the rules of its
  repository; `coor preflight` checks load and usage.
- **An agy settings file and overrides of the claude tool lists.** Not in the
  issue. The lists are constants in `tool_session.rs`.
- **The `libc` or `signal-hook` crates.** Not needed for one flag.
