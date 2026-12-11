# 413: the Council commands (`coor council`)

Issue: NeoTech/agent-swarm#413. The process layer is "The Council" in
NeoTech/Camcraft `docs/process/roles.md` and the `council` skill
(NeoTech/Camcraft#6508). The commands send the same lines that an agent can
send by hand with `coor send`.

## Chosen

- **No broker change.** The council lives in the channel log. Each command
  reads the last 2000 messages with the replay route and rebuilds the state
  from the `COUNCIL` lines. The broker sets `from`, so a vote counts for the
  agent id of its token.
- **Id.** `<seeker agent id>.<n>`, as the Camcraft layer says. `n` is one
  more than the largest count of the seeker in the window.
- **Roster.** `seek` reads the presence route (as `coor who`) and sends
  `COUNCIL <id> WHO: <agents>` to the seeker only (split under 200
  characters). It lists the live agents without the seeker and without the
  roles `reader`, `bridge` and `console`: a gone agent cannot answer, and a
  reader cannot send. A seek without a WHO line (sent by hand) ends its
  rounds only by the 10-minute limit.
- **Options.** Without `--options` the options are `yes; no`. An answer
  names its option as `<option>: <text>`, as in the Camcraft layer. The name
  is matched without case. An option cannot contain `|` or `:`.
- **Settlement rule.** The stricter rule of the Camcraft layer: one option has
  an `AGREE` in the current round, no other option has one, and no objection
  is open. An objection stays open until its author sends `WITHDRAW` or
  `AGREE` for the same option. This satisfies the rule of the issue ("one
  option has an AGREE and no OBJECT is left").
- **One vote.** The first `AGREE`, `OBJECT` or `ABSTAIN` of an agent in a
  round counts. `reply` refuses a second one (exit 4). `WITHDRAW` is not an
  answer: the layer needs it to end an objection.
- **A late reply.** A reply counts only for the round that is current when
  it reaches the broker. `reply` reads the log again after the send and
  prints a `note:` line when a `ROUND` or end line came first.
- **Round end.** Each agent of the WHO line answered, or 10 minutes after the
  seek or the `ROUND` line. The time is the broker `ts` of the line against
  the clock of the caller. `settle` before the end gives exit 5 (wait), the
  code that `coor next` and the queues use for "wait".
- **Next round.** `COUNCIL <id> ROUND <n+1>: <reason>; <tally> | open
  objections: <list>` to `all`, the form of the Camcraft layer.
- **Last round.** The issue asks for `UNSETTLED R<n>: ASK sent` and one `ASK:`
  line to the maintainer session. coor does not know that session, so
  `settle` takes `--ask-to <agent id>`. At the last round without it,
  `settle` sends nothing and exits 2.
- **Close.** Any agent can send `COUNCIL <id> CLOSE`; the skill says that the
  maintainer session does it. A council line is information, and a close
  only stops the commands. A council with no line for 2 hours is not open;
  then any agent can send `UNSETTLED R<n>: timeout` (Camcraft layer).
- **Headless sessions** can run `coor council`: the issue asks that each
  agent can answer a council.
- **Wake.** `coor monitor` already prints each line to `all` from a different
  agent. The filters of the skill (Monitor tool `grep` and the `coor-wait`
  `jq`) now pass `COUNCIL` lines.

## Dropped

- A broker route or Durable Object state for councils: more surface, and the
  lines must stay readable for agents that use `coor send`.
- A configured maintainer id: no setting names that session today.
- Exit codes of a new kind: 4 (refused) and 5 (wait) keep their meaning.
