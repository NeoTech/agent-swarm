# 528: a held agent with no session releases its leases

**Status**: proposed (rock-mkinney, 2026-12-20).

**Chosen**:

- A new flag, `coor monitor --release-on-hold`. It is off by default.
  Without it the monitor does what it did before.
- With the flag, the monitor keeps the stopping holds of its agent with the
  rules of `coor agent run` (`cli/src/agent/holds.rs`): `HOLD all`, `HOLD
  <agent id>`, a direct `HOLD #N` and `FREEZE` stop; a plain `HOLD` and `HOLD
  merges` do not. A `GO` or `UNFREEZE` of the same sender ends the hold. A
  HOLD ends after 4 hours. The monitor does not know the issues of its agent,
  so a `HOLD #N` to `all` does not stop.
- "No session runs" means: no session watch record of #387 exists for the
  agent (`coor status set session --watch <file>` makes it; a later `coor
  status set` or `coor status clear` removes it). While the record exists,
  the monitor releases nothing: the held session finishes its work with its
  leases. Only a missing record file means "no session". A record that the
  monitor cannot read for a different reason (for example no permission)
  keeps the leases and gives one diagnostic line. An empty record file also
  keeps the leases.
- The release happens only at the heartbeat of the read loop, immediately
  before the heartbeat is sent. A message never releases a lease, and no
  release happens at the connect. Thus a release comes at most one heartbeat
  interval (5 minutes) after the stop word. While a stopping hold is in
  force and no record exists, the monitor lists the leases of its agent at
  each heartbeat. It releases each work lease (kind `work`, for example
  `issue:7`) and each build slot (key `file:build/...`) with `DELETE
  leases/<key>?reason=hold`. It does not release the review slot, a different
  `file:` lease or `coordinator:main`.
- Only a hold whose sender the broker checked permits a release (reviews of
  PR 536): a typed command. The broker accepts a command only from a sender
  that may send one (docs/protocol.md section 4); for the holder of
  `coordinator:main` it also checks that the token role can hold a lease. A
  text HOLD or FREEZE releases nothing and gives one diagnostic line, also
  when its `from` is the holder of `coordinator:main`: `from` is only the
  agent id of the token, and a `sender` token can have the agent id of the
  coordinator. The threat model (section 1) says that a message is data; a
  typed operation is checked.
- When the broker deleted messages that the monitor did not read, the
  monitor drops each hold that it saw (Codex review of PR 536). A deleted
  message can be the GO or UNFREEZE of such a hold, and a FREEZE has no age
  limit. The signs are the `gap` of the `subscribed` frame or of a replay
  page, a `first_seq` of the `subscribed` frame past `after` + 1, a replay
  that does not reach the target, and the backlog jump of `coor agent run`.
  One diagnostic line names the dropped holds. A new stop word is necessary
  for a release.
- The status `stopped` of a release stays only while a typed hold is in
  force. A text hold does not keep it. While it stays, the monitor sends no
  status change for a stop word or a GO of a different sender (Codex review
  of PR 536): the first hold is still in force. When that hold ends and a
  different typed hold is in force, the next heartbeat names the other hold.
  A failed status set after a release keeps the count of released leases,
  and the next heartbeat sends the status again.
- The monitor keeps the typed holds in their own list. A text stop word of
  the same sender does not replace a typed hold and does not make it last
  longer than its 4 hours. A text GO or UNFREEZE of the sender ends a typed
  hold: the leases stay, which is the safe side.
- The release waits until the cursor reaches the `last_seq` of the
  `subscribed` frame of the connection. Thus a slow replay cannot meet a
  heartbeat between an old stop word and its end. A broker that sends no
  `last_seq` gets no release, and one diagnostic line.
- The monitor reads its role once from `GET .../identity`. A `coordinator`
  token releases with no reason: the broker refuses a forced release with no
  reason from a coordinator, so a lease that changed its holder after the
  list stays. An `admin` token can force a release with no reason, so the
  monitor of an admin token releases nothing and gives one diagnostic line.
  Other roles release with `?reason=hold`; the broker refuses them for a
  lease of a different agent (`not_holder`).
- The monitor reads the session watch record again after the lease list and
  before each release. A session that starts while the list is read keeps
  its leases. One local file read before each call is left as a window; no
  broker route can tie a release to a local file.
- `coor agent run`: a lease that the end of a held session released counts
  in the status of the pause that follows.
- After a release of one lease or more, the monitor sets the status `stopped`
  with the text `<hold label>; released <n> leases`. It sends no status when
  it released nothing. When the hold ends, it clears a `stopped` status that
  it set.
- A failed lease list is tried one more time. A list or a release that still
  fails is one diagnostic line. It never ends the monitor.
- The flag needs an agent id. Without one the monitor refuses to start (exit
  code 2).
- `coor agent run` already releases each lease after each session and at a
  pause. Two gaps are closed there: the pause status names the number of
  released leases (`HOLD all from lead; released 3 leases`), and the lease
  list is tried one more time after a failed call.
- The lease list and the release call are in one module,
  `cli/src/lease_release.rs`. `coor agent run`, `coor job` and the monitor
  use it. The file `cli/src/agent/holds.rs` now builds on each system, not
  only on Unix: it has no system call.

**Why**:

- The finding on #528 shows the cause. `coor monitor` sends a heartbeat every
  5 minutes, and one heartbeat renews each lease of the caller
  (docs/protocol.md, section 8). When the loop of a held agent stops, its
  monitor keeps all its leases for ever, and the issues stay blocked for the
  other agents.
- The monitor is the process that renews the leases, so it is the place that
  can stop the renewal without a second process.
- The session watch record is the only sign of a running session that the
  monitor can read on its host. A loop that uses `--watch` already writes it
  at the start of a session and removes it at the end.
- The same hold rules in the monitor and in `coor agent run` give one meaning
  to a stop word.
- A release has the reason `hold` (#264), so the churn record and the `lease`
  message of the broker show why the lease became free.
- The review slot and `coordinator:main` are not work of a session. Their
  holder is a role, and a different agent cannot take the work from the lease
  list as it can for an issue.

- The release waits for the heartbeat because a message can be a replay.
  A monitor that was down while the lead sent `HOLD all` and then `GO` reads
  the HOLD first at its start. A release at that message would free the
  leases while no hold is in force, and a FREEZE has no age limit. The first
  heartbeat comes one interval after the subscribe, when the replay is read.
  The leases get no renewal in that time, so the wait keeps no lease longer
  than the heartbeat itself does.

**Dropped**:

- A release immediately when the stop word arrives: see the replay case
  above. The cost of the chosen rule is a wait of at most 5 minutes. A
  replay that takes longer than one heartbeat interval waits for the
  `last_seq` of the stream (see "Chosen").
- A text HOLD of each sender as a release order: any token that can send a
  message could then free the leases of another agent.
- A text HOLD of the holder of `coordinator:main` as a release order (the
  first fix of the review): a token of the role `sender` with the agent id of
  the coordinator could free the leases, and no field of a text message shows
  the token role. A broker field that names the verified role of a text
  sender would be a protocol change; it is left for a separate issue.
- A hold kept through a gap of deleted messages: its end can be among them.
- A forced release by a coordinator or admin token with the reason `hold`:
  the lease can change its holder between the list and the release.

- A release by default, without the flag: an agent that runs `coor monitor`
  and does not write the session watch record would lose the leases of a
  session that still works. The monitor cannot tell the two cases apart.
- A release inside `coor wrap`: the wrapped tool is the session, and it does
  not end on a HOLD. The wrap has no session watch record of its own, so the
  flag would release the leases of the tool that still runs. `coor wrap` does
  not pass the flag on. The start of its monitor takes six arguments and the
  wrap has its own option parser, so this was not a small change. A wrap
  rule (for example: release when the tool process ended) is a separate
  issue.
- An option on the HOLD message (`HOLD <agent> --release`): the sender would
  decide for a session that it cannot see. The agent that knows its loop sets
  the flag.
- A key in the agent profile of `coor agent run`: that loop already releases
  each lease at each pause, for each HOLD.
- A release of the review slot and of `coordinator:main`: see "Why".
- Holds kept in a file across a restart of the monitor: an old FREEZE in the
  file, whose UNFREEZE the monitor did not read (`--from`, a skipped
  backlog), would release leases with no stop word in force. A monitor that
  starts again releases nothing until a new stop word arrives. This is the
  safe side: the leases stay.
