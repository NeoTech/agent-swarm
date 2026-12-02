# 238: The fleet list follows live streams

- **Status**: proposed

## Chosen

- One broker rule (`worker/src/live_state.ts`) gives each agent a live
  state. The console snapshot (`live_state`) and the presence route
  (`state`, so `coor who`) both use it:
  - A stream is live when it is open, its token has not expired, and a
    heartbeat or the connection came less than 10 minutes ago (two monitor
    heartbeats of 5 minutes). A stream from before #63 has no time and
    counts as live.
  - `gone`: no live stream. `idle`: a live stream, but no activity event
    (connect, message, lease change) for 30 minutes. `live`: both.
- The snapshot fields `streams` and `connected` now count live streams
  only. A dead stream that the runtime has not closed does not count.
- One client rule hides a `gone` agent in each agent list: the fleet of
  both consoles, the `coor console` address picker, and the web console
  `To` list and owner chips. An agent that holds a live lease stays in the
  list. `g` (TUI) or the `Gone` chip (web) shows the hidden agents. The
  fleet title shows the count (`12 gone, 14 days: g`, `Gone (12)`).
- A retired agent (#150, all tokens ended) has no live stream, so it is
  always `gone`. The gone rule does not apply to it: only `R` or the
  `Retired` chip shows it, and it is not in the gone count. Each filter
  adds its own agents, and the services, role, owner and search filters
  then apply. `schema/fleet-list-cases.json` holds each combination of
  `R`, `g`, Show services and the role filter, and the tests of both
  consoles read it, so the TUI and the web console cannot disagree.
- A lease keeps a gone agent in the list only while it is live
  (`expires_ms` after `broker_time`), in both consoles.
- A gone agent keeps its record, last seen time and messages. The record
  ages out after 14 days, as before.
- `coor console` reads a new snapshot each 5 seconds (it was 30 seconds),
  as the web console does. The health request stays at 30 seconds.
- The `coor console` fleet row shows `alias [agent-id]`. The web fleet row
  shows the alias and keeps the agent ID in the row title and the profile
  card. In both consoles, a row with two or more live streams of one
  agent says `N sessions use this name`.
- `coor who` has a `STATE` column and `--live`, which omits gone agents.
- A web `To` choice that turns gone stays chosen after a refresh, so a
  5-second refresh does not clear the address of a draft.
- Compatibility: a new client with an older broker uses `connected` (or
  `stale` for `coor who`). An agent without either field is not hidden.
  An older client ignores the new field.

## Why

- The maintainer saw many stale workers in the fleet, while `coor who`
  showed a few live agents. The fleet listed each activity or token record
  of 14 days, and it counted a dead socket as an open stream.
- The rule lives in one broker module, so the console and `coor who`
  cannot disagree. The clients only filter on the state.
- A lease holder stays visible: it blocks an issue, and a GitHub-only
  holder (#202) never has a stream.
- 30 minutes for `idle` is more than six monitor heartbeats, so a quiet
  worker that waits on its monitor shows as idle, not as gone.

## Known limits

- An agent that uses HTTP only (`coor send`, the HTTP lease heartbeat) and
  never runs `coor monitor` has no stream, so it is `gone` and hidden. The
  issue defines the state from the open streams, as `coor who` has them.
  Such an agent stays visible while it holds a lease.
- The issue asks for two removal times: "within one heartbeat period"
  (Done means) and "no heartbeat for twice the heartbeat time" (item 6).
  A clean stop closes the socket, and the agent leaves at the next
  snapshot. A stop without a clean close takes two heartbeats (10
  minutes), as item 6 says. One missed heartbeat must not hide a live
  worker.
- After a network change, the old half-open socket of a reconnected
  monitor counts for up to 10 minutes. The row can show
  `2 sessions use this name` for that time.
- The metrics gauges `open_streams` and `connected_agents` still count
  each open socket, dead or not. They measure sockets, not agents. The
  `coor who` `streams` field counts open sockets for the same reason. Its
  `stale` column marks the dead ones.
- The 5-second snapshot poll of `coor console` costs six times the
  requests and rows of the 30-second poll (`docs/console.md`, Cost and
  limits). No test proves it against the account budgets.

## Dropped

- A push of stream open and close events to the consoles. A 5-second poll
  meets "shows within a few seconds" with no new protocol.
- Delete the record of a gone agent. The operator then loses the last seen
  time and its history (#150 dropped the same idea).
- A heartbeat as activity. Each monitor sends one, so no agent with a
  stream would ever be idle.
- A broker-side filter. The `g` key and the `Gone` chip need the hidden
  agents in the snapshot.
