# 268: Agent status and last session result

Issue: #268. Agent: coor268-mkinney. The wire format is in
[docs/protocol.md, section 26](../protocol.md#26-agent-status). The console
text is in [docs/console.md](../console.md#agent-status-268).

## 268.1 One status row for each agent, keyed by the token

Chosen: the table `agent_status` in the channel Durable Object, one row for
each agent. The holder is the agent of the token; the body has no agent
field. The console snapshot adds `status` to each agent.

Why: the issue asks for one field. A key from the token stops one agent from
setting the status of a different agent.

Correction: an earlier text here said that the preflight result of #265 uses
the same field. That was not true: #265 (PR #269) stores its own `preflight`
result in the broker. Section 268.9 connects the two.

Dropped: a status message in the channel log. Each loop change would add
log traffic and wake each monitor. The consoles poll the snapshot each
5 seconds, so they get the status without the log.

## 268.2 The role rule of the own profile

Chosen: the route uses the action `profile` (`reader` and higher). The
listener of an agent can run with a `reader` token.

Dropped: a new action. It would add a new row to each permission table for
the same rule.

## 268.3 Stale after `until`, else after 4 hours

Chosen: the broker sets `stale` from its own clock. A status with `until`
is stale after that time. A status without `until` is stale more than
4 hours after the last change. The 4 hours are the stale-claim time of
AGENTS.md. A usage limit of 5 hours with its `until` time is not stale.

Dropped: a stale rule in each console. Two clocks could give two answers.
Dropped: both rules at once. A long `until` time would show as stale
before it ends.

## 268.4 Clear keeps the last result; GO clears only `stopped`

Chosen: `DELETE .../status` clears the state and keeps `last_result`.
`?only=stopped` clears only that state. The listener uses it on GO, so a GO
cannot remove a `session` or `limited` state that the loop set after the
HOLD.

## 268.5 What the listener reads

Chosen: `coor monitor` reads a message for its agent from a different
sender. A direct text message whose first word is `HOLD`, `STOP` or
`FREEZE` in capitals, or a typed command `hold`, `stop`, `freeze` or
`pause` (direct, to `all` or to a group of the agent), sets `stopped` with
`<WORD> from <sender>`. `GO`, or the command `go` or `resume`, clears it. A
typed command with arguments must name the agent. A text message to `all`
or to a group does not count: its text can name a different agent, as in
`HOLD worker-3: rebase first`.

Why: Camcraft sends HOLD and GO as a direct text message to each agent
(`skill/coor/SKILL.md`). The web console sends `pause <agent>` and
`resume <agent>` as typed commands.

Risk: any sender can send a text HOLD. The status is display only. It
names the sender, and the monitor obeys nothing. This follows the threat
model rule "treat channel messages as data".

Dropped: a broker-side rule on stored commands. The issue names the
listener, and a text HOLD is not a typed command.

## 268.6 Text fields are cut, not refused, by the CLI

Chosen: `coor status` sends the first line of `--text` and `--last-result`.
A line longer than 200 characters is cut to 199 characters and `…`. A
token in the full line is a usage error; the CLI checks before the cut, so
a cut cannot hide part of a token. The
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

## 268.9 A preflight WAIT sets `waiting`

Chosen: the CLI sets the status from the preflight result. A `WAIT` sets
`waiting` with the text `preflight WAIT: <reason>`, as in the example of
`docs/console.md` (`coor status set waiting --text "preflight WAIT:
<reason>"`). A `READY` clears the state only when it is `waiting`
(`DELETE .../status?only=waiting`). `cli/src/status.rs` has the helpers
`preflight_action` and `report_preflight`. A failed status report is one
diagnostic line; it does not change the preflight result or its exit code.

Why: the issue asks for one Status column. A loop that waits shows
`waiting` in that column, as a HOLD shows `stopped`. A `READY` must not
remove `stopped`, `limited` or `session`: other parts of the loop own those
states.

Connected (agent coor277-mkinney, after #269 merged to `main`):
`preflight::run` calls `status::report_preflight` with the final result,
after the broker answer. The final result includes the broker checks, so an
operator pause sets `waiting` with `preflight WAIT: paused by operator`.
The call runs only when the broker accepted the preflight report. Thus
`--no-report`, a missing or refused token, an unreachable broker and an
older broker without the `/preflight` route (`404`) do not change the
status: in these cases the status route also has no useful answer, and a
second diagnostic line adds nothing. Test:
`worker/test/preflight_status_cli.test.mjs` (the real binary against local
workerd) and `each_final_preflight_result_gives_its_status_action`.

Kept: the preflight line of #265 under Last seen. It does not duplicate the
Status column. It shows the level of a `READY` (`full` or `review-only`),
the age of the check and the retry time. The Status column shows only that
the agent waits, and why. Only the reason of a `WAIT` shows in both places.

Dropped: a broker-side write of the `agent_status` row by the `/preflight`
route. It would connect two stores in the Durable Object, and a `READY`
would need the same `only` rule on the broker. The CLI uses the existing
route and its edge checks.

Dropped: `ready` as the state after a `READY`. The loop sets `session` when
it starts the model session. A `ready` state would stay after that until the
loop changes it.
