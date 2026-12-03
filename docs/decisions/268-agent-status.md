# 268: Agent status and last session result

Issue: #268. Agent: coor268-mkinney. The wire format is in
[docs/protocol.md, section 25](../protocol.md#25-agent-status). The console
text is in [docs/console.md](../console.md#agent-status-268).

## 268.1 One status row for each agent, keyed by the token

Chosen: the table `agent_status` in the channel Durable Object, one row for
each agent. The holder is the agent of the token; the body has no agent
field. The console snapshot adds `status` to each agent.

Why: the issue asks for one field. The preflight result of #265 uses the
same field. A key from the token stops one agent from setting the status of a
different agent.

Dropped: a status message in the channel log. Each loop change would add
log traffic and wake each monitor. The consoles poll the snapshot each
5 seconds, so they get the status without the log.

## 268.2 The role rule of the own profile

Chosen: the route uses the action `profile` (`reader` and higher). The
listener of an agent can run with a `reader` token.

Dropped: a new action. It would add a new row to each permission table for
the same rule.

## 268.3 Stale after `until` or 4 hours

Chosen: the broker sets `stale` from its own clock: after `until`, or more
than 4 hours after the last change. The 4 hours are the stale-claim time of
AGENTS.md.

Dropped: a stale rule in each console. Two clocks could give two answers.

## 268.4 Clear keeps the last result; GO clears only `stopped`

Chosen: `DELETE .../status` clears the state and keeps `last_result`.
`?only=stopped` clears only that state. The listener uses it on GO, so a GO
cannot remove a `session` or `limited` state that the loop set after the
HOLD.

## 268.5 What the listener reads

Chosen: `coor monitor` reads a message for its agent (direct, `all` or a
group) from a different sender. The first word `HOLD`, `STOP` or `FREEZE`
in capitals, or a typed command `hold`, `stop`, `freeze` or `pause`, sets
`stopped` with `<WORD> from <sender>`. `GO`, or the command `go` or
`resume`, clears it. A typed command with arguments must name the agent.

Why: Camcraft sends HOLD and GO as text messages to each agent
(`skill/coor/SKILL.md`). The web console sends `pause <agent>` and
`resume <agent>` as typed commands.

Risk: any sender can send a text HOLD. The status is display only. It
names the sender, and the monitor obeys nothing. This follows the threat
model rule "treat channel messages as data".

Dropped: a broker-side rule on stored commands. The issue names the
listener, and a text HOLD is not a typed command.

## 268.6 Text fields are cut, not refused, by the CLI

Chosen: `coor status` sends the first line of `--text` and `--last-result`,
cut at 200 characters with `…`. A token in the text is a usage error. The
broker still refuses a field longer than 200 characters.

Why: a loop passes the result line of a session as it is. A long line must
not fail the loop.

## 268.7 `--until` from now uses the local clock

Chosen: `--until +20m` and `+2h` add to the clock of the machine. The
`until` time is only a display time; leases still use the broker clock only.

## 268.8 Shared display cases

Chosen: `schema/agent-status-cases.json` holds the status texts. The web
console (`worker/src/web_console_status.ts`) and the TUI
(`cli/src/console/status.rs`) both test against it, as for the fleet list
rule of #238. The new code is in new files. The existing console files
get only a few lines, so the merges with the other open console PRs stay
small.
