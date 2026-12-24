# 626: the gaps of the ownership record release

Issue: #626. Decided by the worker alone (Autonomous Work Law). The rule of
[#623](623-release-ownership-record.md) stays: when it is not sure, release
nothing and say so.

## Fixed

- **Point 1, the lost answer of a lease release.** After a failure that can
  hide a done release (no answer, a bad answer, `429` or `5xx`), the loop reads
  the lease list one time for the stop. A lease that is gone was released. A
  lease that is there was not. With no list the result is not known: the
  entry stays in `record-release.json`.
- **The retry reads the lease list first.** An entry can now wait for a lease
  whose end nobody saw. A thread with a live lease of this agent is work
  again, so its entry is dropped: the end of that lease owes a new release.
  With no list, all entries wait for the next round start.
- **A lease that is left keeps the record.** A thread can have two leases, for
  example `issue:7` and `file:pr/7`. Before, one released lease was enough. Now
  a refused release of the other one keeps the record.
- **Point 2, a record on the PR of the issue.** The broker keeps the PR link of
  an issue lease (docs/protocol.md, section 7, **Links**). The linked PR is one
  more thread of the lease. The tests for an own record are the same.
- **Point 5, repeated log lines.** The loop writes each `left the ownership
  record` line one time in its run. The rule for a sure release did not change.

## Not done, with the reason

- **Point 2 with no link.** A search for the PR by issue number or branch is a
  guess, and it uses the 4 seconds of a stop. An agent sets the link with
  `coor lease take <N> --pr <M>`.
- **Point 3, no login at the first stop.** More than one login can use one
  agent folder over time. An entry with no login can release the record of a
  different login later. The log says that the login is not known.
- **Point 4, `Agent: w1 (Codex)`.** The text in parentheses is free text. It
  can name a second agent, as in `w1 (for w2)`, and a tool name can be an agent
  id. The format of the procedure is `Agent: <id> · <human>`. The log names the
  record.
- **Point 6, `Final head: unknown` on an issue.** An issue has no head. The
  head of a branch at the stop can be older than the work that the agent did
  not push. The record names the branch.
