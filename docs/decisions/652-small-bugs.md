# 652: Small bugs found in v0.1.22

Status: decided by the worker of #652. The maintainer can change it.

## The agent loop acts on an update order

- **Chosen**: `coor agent run` runs `coor update-order <seq>` when no session
  is in progress. [Record 274](274-update-order.md) names the agent loop as
  the listener, and four documents say the same. The other choice was to
  correct the documents. Then an `update all` skips each headless host.
- The loop keeps only the `seq` in `update-order.seq`. The command reads the
  order from the broker and makes each check of #274. The loop trusts no
  field of the message.
- The newest order is enough: a `seq` that is not larger than the last
  answered one changes nothing.
- The step also runs in a pause. A pause stops sessions, and an update needs
  no session. An owner turns the update off with `remote_update = false`.
- The loop starts the new build when `coor --version` is not its own version,
  not only after exit code 0. Agents of one host can share one executable.
  The order of the first agent installs it, and the others get exit code 3.
- An agent with no order of its own gets the new build too. The loop looks at
  the file of its executable when no session is in progress, and asks for the
  version only when the file changed. Each child process of the loop uses the
  path that the loop read at its start: on Linux the path of a replaced
  program names a deleted file.
- The step also runs in the sleep between two rounds and in a preflight wait.
- `coor update-order` exits with code 6 for an error that can pass, and the
  loop tries again only then (or when the time limit ended the command). Before,
  code 1 could be a full disk or a broker with HTTP 500, and code 2 a wrong
  `seq` or a lock that a different run held.
- **Dropped**: a limit on the number of tries. A broker can be away for longer
  than each limit, and then the order is lost.
- The new build starts with `exec` in the same process. A service manager
  sees no end, and a loop in a terminal goes on too.
- **Dropped**: an exit with an error code for the service manager. A loop in
  a terminal then ends.

## The outbox

- **Chosen**: a flush skips an entry outside the 13-day window, sends the
  others and then reports the entry with exit code 2. The file stays, as
  [record 20](20-recovery.md) says.
- **Dropped**: a rename of such an entry. A time after the local clock can
  come from a clock error, and then the entry is good again later.
- **Chosen**: `coor doctor` counts the pending sends that no flush sends.
- **Not changed**: a new token has a new queue. Record 20 says this and waits
  for the maintainer. An option that sends a `.refused` entry again is also
  not here: the runbook asks for a check by hand first.

## The console snapshot

- **Chosen**: the leases have named fields, `modules` is a list as in the
  lease list, and `pick` is not in the answer. `pick` is the retry key of a
  dispatcher request. No console reads `pick` or `modules` of the snapshot.
