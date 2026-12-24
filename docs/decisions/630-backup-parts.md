# 630: the backup of a channel over 8 MiB

`coor backup export` refused the busiest channel. One snapshot can have at
most 8 MiB, and the answer did not say that this was the cause. The issue
permits two ways: an export in parts, or an export with
`--messages-since <days>`. In both, leases, queues, nonces and holds must be
complete.

1. **An export in parts.** The nonce of a message is in its row of the log.
   A snapshot without the old messages has no nonces for them. After its
   restore, a retry of an old send would store the message a second time.
   Dropped: `--messages-since`. Dropped also: the old rows with only the
   nonce. A retry must get the stored message as its answer, and the nonces
   of a busy channel can pass the limit on their own.
2. **The first part fixes the state.** It has the sequence state, all leases
   and the queue state of one transaction. The later parts have only
   messages up to the last seq of the first part. The log only grows at its
   end, and a stored message does not change. Thus the parts agree, with no
   lock and no copy in the broker. Only the retention removes messages, from
   the start of the log. The parts go from old to new, and the broker refuses
   a part that has a gap. Dropped: a stored copy of the snapshot in the
   channel object. It doubles the storage and needs an expiry.
3. **The restore keeps the parts in tables of their own.** The last part
   writes the complete channel in one transaction, as before. A channel with
   half of its log would give an agent a wrong answer. Each part goes through
   the row checks of a complete snapshot. The unique index of the log refuses
   a nonce that two parts have. A refused part, a new channel object and the
   restore of a complete snapshot delete the tables, so that no messages stay
   behind. Dropped: a restore that continues after a stop. The operator runs
   the command again.
4. **The same routes and one file.** `POST backup/export` asks for a part.
   The CLI first asks for the complete snapshot, and uses parts only after
   `backup_too_large`. A small channel gives the same format 2 file as
   before, so an older broker still restores it. The file of a large channel
   has all parts, and `restore` sends them. Dropped: one file for each part.
   One of them could be lost.
5. **Count before the read.** The broker counts the bytes of the log in SQL
   before it loads a message. A log of many times the limit does not fill the
   memory of the channel object. Thus the size in the refusal is a lower
   bound for such a log.
6. **The answer names the cause.** Only a refusal with a fixed text of its own
   goes to the caller. For each other error, the caller gets a general text
   for that route, and the broker log gets the name of the error. The text of
   a JSON or an SQL error can have snapshot content.
7. **The first part counts its state first.** Many leases with long module
   lists can have more than 4 MiB. The broker measures the leases and the
   queue state, and only then adds the messages that fit. The first part can
   have no message. If the state alone is over the limit, the broker refuses
   the export and names the cause. Only about 980 leases or more with full
   lists of long ASCII paths, or fewer with other letters, get there. Dropped:
   leases in later parts. A lease changes between two requests, so the parts
   would not agree without a stored copy (item 2).
8. **A staged lease has its own row.** A row of a Durable Object has at most
   2 MB. The leases of a first part together can have more, so the restore
   does not keep them in one row.

Not exercised: a deployed broker, and a log near the memory limit of a
channel object. The tests use a log of about 9 MiB.
