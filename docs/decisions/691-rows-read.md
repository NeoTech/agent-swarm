# 691: the broker reads fewer database rows

- **Status**: `proposed`, decided by the contributor agent skull-coor691 under the Autonomous Work Law. The maintainer
  can reverse each point.

## The cause

The console snapshot was the main cause, but not because of the unread counts. On the store of the issue, one snapshot
read 269,796 rows:

| Part of the snapshot | Rows read |
| --- | ---: |
| The last 10 events in the profile of each agent: a scan of the activity table for each agent | 174,944 |
| The unread counts | 75,093 |
| The newest host snapshots, three times | 8,640 |
| All other parts | 11,119 |

With the requests per day that issue #691 and its work order give, the console makes about 98 % of the rows of the
measured routes. [Broker performance](../performance.md#rows-read) has the numbers of each route.

## Chosen

- **The activity events are in memory** (`activity_log.ts`). The table has at most 1,000 rows. The first read loads it.
  Each later write changes the table and the copy. Why: one object is the only writer of its storage, and an index
  writes one more row for each event.
- **The newest 101 unread numbers of each agent are in memory** (`unread.ts`). A snapshot reads only the new messages. A
  new message goes in at the new end. A receipt or the retention takes messages away at the old end. So the count is
  exact without a new count.
- **The partial index `messages_unread` replaces `messages_recipient`.** It has only text messages and each column of
  the count. A text message writes as many rows as before. A lease message or an event writes one row less.
- **The host history is in memory** until the agent sends a new snapshot. The newest snapshot of each agent comes from
  one lookup for each agent, and one snapshot reads this one time.
- **The clean-up runs in the alarm, and in a read at most once in five minutes.** It also runs at once when an agent or
  an event is past its time. A read leaves out each row that the clean-up would delete, so no answer shows a late
  clean-up.
- **The time of the next clean-up is in memory.** Each send and each lease call read 1,200 rows for it. The value can be
  too early, never too late. An alarm that is too early deletes nothing and reads the time again.
- **An index on the release time of `lease_cycles`.** Each release writes one row more. A clean-up of an old cycle
  writes one row more too. The snapshot then reads only the churn window, and a release reads the table no more than
  one time (it was up to three times).
- **The old hours of the counters go once in each hour**, not at each count.
- **The web page asks about once a minute while its tab is hidden**, and at once when the tab is shown again. Why not a
  full stop: the browser notifications, the count in the tab title and the alert for a stalled agent come from this
  request, and they help most when the person looks at a different tab. A hidden tab reads all pages of the new
  messages, so an alert does not wait behind a backlog. It asks for no GitHub title and no public health.

## Dropped

- **A cache of the whole snapshot.** It must have one copy for each set of rights. The snapshot is now small, so the
  risk that one reader sees the data of a different one has no gain.
- **An index on the time of `host_snapshots`, `console_agents` or `console_activity`.** Cloudflare bills a written row
  as 1,000 read rows, and each host post would write two rows more. A scan each five minutes costs less.
- **One read of all tokens for a snapshot.** It saves about 1,000 rows of 3,900. It changes the profile code for a small
  gain.

## Effect to know

- The values in memory go when the object stops. The next snapshot then reads about 12,800 rows, still 21 times fewer.
- The first start of the new version makes the two indexes one time. On the store of the issue this reads about 27,000
  rows and writes about 6,300. A rollback makes the old index again: about 40,000 rows read and 20,000 written.
- The older version does not remove `messages_unread` and `lease_cycles_released`, so after a rollback a text message
  writes one row more (14, not 13), and nothing breaks.
- `GET /presence`, the build slot routes and `/metrics` did not run the clean-up of the host snapshots. They could use
  a snapshot older than 24 hours until some other read ran it. They now leave such a snapshot out, so a build slot
  request that names this host gets `404 unknown_host` at once.
