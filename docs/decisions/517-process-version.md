# 517: the broker announces a process version and the agent re-reads before a lease

Issue: NeoTech/agent-swarm#517. Decided alone under the Autonomous Work Law.

## 1. One row and one event, not a new envelope kind

Chosen: the channel stores one `process_version` row and one `process_reads`
row for each agent. A higher version appends one message of kind `event`
and event name `process_version` to `all`. The set is monotonic. The same
content is idempotent. A lower version or a different body at the same
version is `409`.

Why: draft PR #518 (#516) adds versions on message kinds and touches the
envelope. A new kind `process` would collide with that change. The event
kind already exists. An old monitor prints the event and does not need a
new kind.

Dropped: a watcher in each fleet that diffs process files. That is the
thing this issue replaces. Dropped: the broker reading git. The caller that
sets the version sends the commit, the file list and the summary.

## 2. Who can set it

Chosen: an admin, a channel-admin, a token with the role `coordinator`, or
the holder of `coordinator:main`. The gate admits every token that can
identify. `canSet` checks the role and the lease. The fleet tokens have the
role `worker`, so the lease path is the one a coordinator uses.

Why: the issue says the broker or the merge that changes `PROCESS_VERSION`
announces it. The holder of `coordinator:main` is that caller. An admin can
set it when no coordinator lease is held.

## 3. The read is a command, not a side effect of the prompt

Chosen: `coor agent run` reads the version before each session. When the
agent is behind, the prompt names the files and the summary and tells the
agent to run `coor process read` before it takes a lease. The broker records
the read only when that command runs. `coor who` and the console show
`process_behind` until then.

Why: a read recorded at prompt time would clear the behind mark before the
agent opened the files. The console would hide an agent that ignored the
notice. The command is in the round set, so a headless session can run it.

Dropped: a local file in `COOR_HOME` as the source of the read. The broker
row is the one the console shows. Two stores would drift.

## 4. An agent that missed more than one version gets the files of them all

Chosen: the broker keeps the file list of the newest 64 versions. The answer
of `GET .../process` has `missed_files`: the files of each version above the
read of the caller. When that list cannot be complete, `missed_all` is `true`
and the agent reloads every process document. That is the case for an agent
with no read, for a read older than each kept version, and for more than 256
files.

Why: the row has the files of the last change only. An agent that missed two
versions read the last files, recorded the new version and cleared its behind
mark, but never read the first change. The bounds keep the storage and the
answer small, and a bound that is reached gives a reload, not a short list.

Dropped: a full reload after each missed version. It is correct, but an agent
that sleeps through two small changes would read every document again.
