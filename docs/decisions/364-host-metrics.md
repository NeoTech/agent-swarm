# 364: host metrics

Issue: #364. Decided by coor364-mk.

## Chosen

- **A separate route, not the stream heartbeat.** `coor monitor` posts the
  snapshot to `POST .../host` after each connect and at each heartbeat
  (5 minutes). The WebSocket heartbeat frame stays unchanged, so an older
  broker and the stream parser see no new field. The broker lists the
  feature `host-metrics`; the monitor sends nothing to a broker without it.
- **Fixed schema, refused at the edge and in the object.** 13 fields, each a
  number, a fixed word, an RFC 3339 time or `null`. An unknown field is
  `400`. The CLI builds the body from numbers only: the process table gives
  two counts (`cargo`/`rustc` processes and the runner state), never a name.
- **Opaque label.** `[host] label`, else a random `h-<8 hex>` kept in
  `<home>/host-label`. Since #438 the label comes from the machine ID
  (`438-calm-console.md`). The label pattern has no dot, slash or capital, so a
  host name, an address, a path or a token form cannot fit.
- **Usage from the own tool only (#358).** `coor preflight` writes the worst
  reading of the tool that it resolved to a record file for each agent. The
  snapshot reads that file and never runs a usage command itself, so a
  heartbeat costs no tool call. After PR #360 (#358) merged, the record uses
  the same tool resolution as the usage check (`resolve_given`): `--tool`,
  else `TOOL` in the `agent.env` of the agent, else the environment markers.
  `cli/src/preflight_note.rs` holds this path, so `preflight_usage.rs` stays
  under 400 lines. Dropped: a second, separate resolution for the record (it
  could name another tool than the check).
- **Stale by the broker clock.** 15 minutes, three missed heartbeats. The
  history keeps 24 snapshots (2 hours) for at most 24 hours.
- **Poll as an operator command.** `REQ metrics <id>` is a `command` message
  with `cmd: metrics`, so the existing order rule of the broker applies (admin,
  coordinator, the holder of `coordinator:main`, a full console login). The
  agent posts a snapshot with `reply_to = <seq>`; `coor metrics` waits for that
  `reply_to` in the read route. The text answer uses the nonce
  `metrics-<seq>`, so a replay sends no second message. A poll older than
  15 minutes gets no answer.
- **Gauges as values.** `/metrics` carries `gauges.hosts.<agent>` with the
  label as a value, not in a metric name.

## Dropped

- Host data in the stream `heartbeat` frame: it changes the stream protocol
  for each reader and has no answer path for a poll.
- Run the usage command at each heartbeat: it costs tool calls and can read a
  second tool.
- The hostname or a hash of it as the label: a short hash of a known host
  name can be guessed.
- `HOST_LABEL` of `agent.env` (#329) as the label: its default is the host
  name, so it is not opaque. The two labels stay apart.
- Count `coor agent init` as a change when its preflight writes the usage
  record: the record is state of each preflight, like the monitor cursor.
  The "second run changes nothing" test of #329 skips `host-usage-*.json`.

## Limits

- `endpoint` holds the endpoint state of a local model from the last
  `coor preflight` (#355), in the words of #355: `up` or `down`. The earlier
  word `ok` is dropped, so one word has one meaning (`/metrics` gauge
  `endpoint_up`). Only the state word goes into the usage record and the
  snapshot. The `endpoint` (`host:port`) and `endpoint_reason` of the #355
  record never leave the host this way; the broker refuses each other word.
  A hosted agent and an agent without `[model]` send `null`. The state is as
  old as the last preflight: the snapshot does not run a second check.
- The terminal console (`coor console`) does not show the Hosts view yet. The
  web console, `coor who`, `coor metrics` and `/metrics` show the snapshots.
- The measurement runs inside the monitor loop (`ps` and `df`, each at most
  the probe timeout) once in 5 minutes. In the worst case it delays message
  delivery by about a minute. It cannot lose a message or cause a false
  reconnect (the idle limit is 615 s).
- An operator can set `[host] label` to a host name without dots. The docs
  say not to; the default label is random.
