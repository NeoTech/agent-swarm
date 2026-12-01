# Issue lease kinds

Status: proposed - waits for the maintainer.

## Choice

Accept `review` and `fixup` as issue lease kinds. Keep `work` as the default.
These kinds label the log, feed and metrics. They do not change lease limits.
An issue lease keeps the normal heartbeat expiry and module overlap warning.
Only the `review` key has the 90-minute hard limit and requires a PR number.

Use `lease.hold_ms.review_issue` for an issue review. Keep
`lease.hold_ms.review` for the old review lock. Use `lease.hold_ms.fixup`
for an issue fix. Live lease gauges count the wire kind, including `fixup`.
The review queue keeps its own slots and gauges. An issue kind does not
use a queue slot or stop queue reservations.

## Reason

Issue #104 requests labels that show the task in the channel feed.
Separate hold metrics prevent confusion with the old review lock.
Key checks keep the old review lock rules separate from issue labels.

## Dropped

- Use `work` for all issue tasks. It hides the task from the feed.
- Apply review queue limits to issue labels. Issue #104 excludes this.
- Require `--pr` for issue reviews. This would change the issue lease form.
- Add only `review`. The same issue label rules also support `fixup`.

## Checks

CLI tests check all issue kinds. Worker tests check input, events, listing,
heartbeat expiry, one holder, overlap warnings, backup restore and hold
metrics. Queue tests check both orders: a queue before an issue label,
and an issue label before a queue.
