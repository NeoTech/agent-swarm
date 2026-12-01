# 164: audit history follow-ups (answer limit, test, admin secret error)

- **Status**: proposed
- **Issue**: #164 (follow-ups from the review of #160)

## Chosen

1. **Answer limit.** The audit route takes `limit` (1 to 5,000, default
   1,000). The broker also stops an answer at 4 MiB of entries. The answer
   has `more: true` when it leaves out a matching entry. `coor admin audit`
   gets `--limit <n>` and writes a note to stderr when `more` is true.
2. **Test.** The scrub test reads `audit_entries` and `audit_security`. A new
   test checks the 30-day retention of a security entry.
3. **Error text.** With only the broker admin secret in the settings folder,
   `coor admin audit` says that the admin secret cannot read the audit
   history and names the roles admin, channel-admin and coordinator.

## Why

- One answer could hold 25,000 entries. Long reasons or kill-switch lists
  could come near the CLI answer limit of 8 MiB. The byte budget holds for
  each entry size; the count limit alone does not.
- A default of 1,000 keeps the usual answer small. The newest entries come
  first, and the filters reach the older entries.
- The note goes to stderr so that the tab and JSON lines on stdout stay
  clean for scripts.

## Dropped

- **Paging with a cursor** (`before=<seq>`): two tables with separate
  sequence numbers make a cursor complex. The filters and the limit are
  sufficient for 30 days of history.
- **No default limit** (only `--limit`): the large answer stays possible
  without the byte budget.
- **A larger CLI answer limit**: it moves the problem, it does not close it.
