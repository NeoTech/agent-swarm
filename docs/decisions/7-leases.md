# 7: issue leases, heartbeat expiry and the review lock

Issue: #7. Research: NeoTech/agent-swarm#11, comment "Research 4/7" (also
5/7 and 6/7). The protocol is in `docs/protocol.md`, sections 7 to 9.

Issue #7 depends on #2 (broker), #3 (CLI) and #6 (tokens). The branch is
made on the branches of #2 and #3. Issue #6 is not done: the identity is the
local test identity of `docs/decisions/2-broker-worker.md` (2.4). The agent
took each choice below alone. The maintainer can overrule each entry. The
working name `coor` and the WebSocket and HTTPS transport are kept from
`1-repo-layout.md` and `2-broker-worker.md`.

## 7.1 One holder: the lease key is the primary key

- **Status**: proposed.
- **Chosen**: the leases are a SQLite table in the Durable Object of the
  channel. The lease key is the primary key. A take is one synchronous
  transaction with no wait: delete the expired leases, read the key, then a
  plain `INSERT`.
- **Why**: the Prime Directive ("No double lease"). The object handles one
  request at a time, so two takes cannot run together. The primary key is a
  second guard: the storage refuses a second row for a key, also after a
  code fault.
- **Corrected at the review fix**: the first text said "the object handles
  one request at a time". That is not the guard (`docs/protocol.md`, section
  7, text from #2): the input gate holds other requests only while the code
  waits for storage. The guard is the one `transactionSync` with no `await`
  between the read and the write, and the primary key.
- **Dropped**: the key-value storage API (no index on the expiry time); a
  lease table in a separate object (two objects cannot change in one
  transaction, and each lease change must write a message).

## 7.2 Expiry from the broker clock only

- **Status**: proposed.
- **Chosen**: the broker sets `expires_at` = broker time + 15 minutes at a
  take and at a heartbeat. A lease is live while the broker time is less
  than `expires_at`. No request has a time field: the broker refuses a take
  with an unknown field, and the CLI has no option for a time.
- **Chosen**: two paths delete an expired lease. (1) The alarm of the object
  runs at the earliest `expires_at`. (2) Each lease request and each
  heartbeat deletes the expired leases before its own work. Each path writes
  the `expire` message.
- **Why**: Research 4/7 (heartbeat each 5 minutes, expiry after 15 minutes,
  a Durable Object alarm). Path 1 gives "no manual step". Path 2 makes the
  result correct when the alarm is late: a late alarm cannot give a double
  lease, and a late heartbeat cannot make an expired lease live again.
- **Note**: the lease list (`GET .../leases`) is a lease request of path 2.
  Thus a read can write `expire` messages into the log
  (`docs/protocol.md`, section 7, "List").
- **Chosen**: a heartbeat never makes `expires_at` earlier. If the broker
  clock goes back, a lease lives longer, not shorter, and there is still one
  holder.
- **Chosen**: the object has one alarm for two jobs (message retention of #2
  and lease expiry). It is set to the earlier time. An alarm that is too
  early does nothing and sets the next one.
- **Dropped**: a client time in the request (a wrong client clock could keep
  a lease for ever); expiry only by the alarm (an alarm can be late); expiry
  only on request (a channel with no traffic would not write the `expire`
  message).

## 7.3 Short lease times only in the local test mode

- **Status**: proposed. Issue #6 must remove this with the test identity.
- **Chosen**: the times are constants (15 minutes, 90 minutes). With
  `COOR_DEV_AUTH` = `insecure-local`, the variables `COOR_TEST_LEASE_TTL_MS`
  and `COOR_TEST_REVIEW_LIMIT_MS` can make them shorter, never longer.
- **Why**: a test must see the alarm expire a lease in workerd, and cannot
  wait 15 minutes. The rule tests of the lease table use a test clock and
  the real 15 minutes. A broker without the test mode ignores the variables.
- **Dropped**: a time setting for each channel (not asked for); a test that
  waits 15 minutes; no workerd test of the alarm.

## 7.4 A second take by the holder is a renew; a different declaration is refused

- **Status**: proposed.
- **Chosen**: a take by the holder renews the lease (HTTP 200, same
  `lease_id`, no message). An empty module list means "no change". A
  different kind, `pr` or module list gets HTTP 409 with the new code
  `lease_differs`.
- **Why**: the protocol of #1 says that a second take renews. A take is then
  safe to send again after a lost answer. A silent change of the modules or
  of the reviewed pull request would hide a lease change from the channel,
  because a renew writes no message.
- **Dropped**: a silent update of the declaration; an update that writes a
  second `take` message (possible later, if agents need it).

## 7.5 The module overlap warning

- **Status**: proposed.
- **Chosen**: paths are compared by parts (`crates/post` overlaps
  `crates/post/src`, not `crates/postfix`). The warning is between `issue:`
  leases of different agents. The take succeeds. The answer and the `take`
  message have `overlap`. The broker also writes `event` messages
  (`lease_overlap`): one to the new holder and one to each other holder.
  `coor lease take` prints one warning line on stderr.
- **Why**: issue #7 ("a warning line to the two agents. It is not a
  refusal"). `coor monitor` does not print a message that its own agent
  sent, so the `take` message alone does not reach the new holder. An
  `event` message with an address reaches each of the two agents.
- **Chosen**: a path has one normal form (no `.`, `..`, empty part or `\`).
  The broker refuses each other form. The CLI drops one `/` at the end.
- **Limit**: the warning compares only the modules of `issue:` leases. A
  `file:` lease gives no warning and gets none: `file:crates/post/x.rs` of
  one agent and the module `crates/post` of a different agent are two
  leases with no warning. A `file:` lease is a lock on one hot file, and a
  take of the same `file:` key is refused. A warning between a `file:` key
  and a module is possible later if the agents need it.
- **Limit**: keys and paths are compared as exact text. Two paths that
  differ only in letter case or in Unicode form (NFC, NFD) are two keys,
  also on a file system that reads them as one file (macOS, Windows). Agents
  write a path as `git ls-files` shows it. One folded form for each key was
  dropped: a Linux checkout can hold `README.md` and `readme.md` as two
  files, and Unicode data in the Worker and in the CLI must agree.
  Replaced by [decision 657](657-one-text-form.md).
- **Dropped**: a plain text prefix test (false warning for `crates/postfix`);
  a warning for two leases of the same agent; a refusal; the comparison with
  the PR diff (a later step, Research 4/7).

## 7.6 The review lock

Issue #82 supersedes this choice for the queue commands. The maintainer
accepted one review lease for each PR, with channel and host limits. See
[review and merge queues](82-review-merge-queues.md). The text below records
the old channel lock, which remains for older clients.

- **Status**: proposed - waits for the maintainer. The agent cannot take
  this choice alone, because it does not follow the text of issue #7.
- **Question for the maintainer**: is the review lock one lock for each
  channel (key `review`, the choice in the code now), or one lock for each
  pull request (key `review:<pr>`, the text of issue #7)?
- **Recommended**: one lock for each channel. The code stays on this option
  until the maintainer answers.
- **Chosen**: one key `review` for each channel, with `pr`. A different
  agent gets `lease_held` and sees the `pr` under review. The holder cannot
  change the `pr` (7.4). Heartbeats renew the lock. A hard limit ends it 90
  minutes after the take.
- **Why**: Research 4/7 and the rule of NeoTech/Camcraft: one PR review at a
  time, and the 90-minute rule of `.claude/pr-review.lock`.
- **Note**: issue #7 says "one review for each PR". The protocol of #1 has
  one lock for each channel. This work follows the protocol and the rule of
  NeoTech/Camcraft. A lock for each PR (`review:<pr>`) is a small change if
  the maintainer wants it.
- **Dropped**: a key for each PR; a lock with no hard limit.

## 7.7 Messages of the broker use the sender `broker`

- **Status**: proposed. Issue #6 must refuse a token for this agent id.
- **Chosen**: a `take` message has `from` = the new holder. A `release`
  message has `from` = the agent that released. An `expire` message and the
  overlap warning have `from` = `broker`. The test identity refuses the
  agent id `broker`.
- **Why**: no agent causes an expiry. With `from` = the old holder,
  `coor monitor` of that holder would not print the message, and the holder
  must know that its lease is gone.
- **Dropped**: `from` = the old holder; a new envelope field.

## 7.8 The lease change and its message are one transaction

- **Status**: proposed.
- **Chosen**: the table change and the `lease` message are in one
  `transactionSync`. The `messages` table gets the columns `kind` and
  `extra` (the lease object as JSON, or the event name).
- **Why**: issue #7 ("Each lease change is a `kind: lease` message") and the
  Prime Directive: a lease change without its message, or a message without
  its change, must not be possible.
- **Note**: there is no migration for the new columns. The table of #2 is
  not released and no broker is deployed.
- **Note**: the code nests `transactionSync` three levels deep (the lease
  desk, the lease table, then the expiry and the log append). The tests run
  this in workerd. `worker/src/lease_desk.ts` names the Cloudflare page to
  read again when the runtime version changes.

## 7.9 The CLI: `renew`, the exit code 4 and retries

- **Status**: proposed.
- **Chosen**: `coor lease take|renew|release|list`. A plain number is an
  issue (`1422` = `issue:1422`). `renew` is one HTTPS heartbeat; with a key
  it fails if the caller does not hold that lease.
- **Chosen**: exit code 4 means "you do not hold the lease": a different
  agent holds the key, or the lease of the caller is gone. The codes 0, 1, 2
  and 3 stay as in `3-cli-monitor-send.md` (3.7).
- **Why**: an agent script must tell "pick a different issue" (4) from
  "the broker is down: use the GitHub claim rules" (1), Research 6/7.
- **Chosen**: each lease call makes three attempts on a transient failure.
  Each call is safe to send again (7.4).
- **Changed at the review fix**: a release that is sent again after an
  attempt with no answer can get `404`, `not_found`. The first attempt
  released the lease, or the lease was already gone. The CLI then exits
  with code 0, prints `{"op":"release","key":"<key>","answer_lost":true}`
  on stdout and one note line on stderr. Before the fix this was exit code
  4, "you do not hold the lease", and an agent script could read it as "a
  different agent holds the issue". `not_found` means that no agent holds
  the key, so the release is done.
- A `not_found` on the first attempt stays exit code 4: the broker gave a
  clear answer and the caller did not hold a lease. A `403`, `not_holder`
  on a later attempt also stays exit code 4.
- **Chosen**: the output is the JSON answer of the broker on one stdout
  line. No new dependency.
- **Dropped**: issue #7 lists `take`, `release` and `list`; `renew` is added
  because an agent without a running monitor needs a heartbeat command.

## 7.10 Not in this work

- **Status**: proposed.
- A release by an agent with the `admin` role: it needs the roles of #6.
- The `lease` role (Research 5/7): each caller with a valid identity can
  take a lease until #6.
- The mirror to GitHub claims (#8). The AGENTS.md 4 h and 48 h rules of
  NeoTech/Camcraft do not change.
- A limit of 1000 live leases for each channel is new (HTTP 413). It stops a
  caller that makes `file:` keys with no end.
