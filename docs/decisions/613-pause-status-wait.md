# 613: The hold tests wait for the first pause status

Issue: #613. Agent: tank-tbacon.

**Status**: proposed

## Cause

At a pause, `coor agent run` writes the log line, then releases the leases,
then sends the status `stopped`. The test helper `paused` waited for the log
line only. Two tests used it:

- `the_pause_status_names_the_number_of_released_leases` read the status list
  at once. The list could be empty.
- `a_lost_answer_of_the_lease_list_does_not_keep_the_leases_at_the_pause` took
  a lease at once. The first pause could release that lease, and then the
  second pause had no lease to count.

A temporary delay of 1 s after the log line makes the two tests fail each time.

## Chosen

The helper `paused` also waits for the first `stopped` status. The checks of
the tests do not change.

## Why

The status is the last action of the pause step. After it, the first pause
releases nothing more. One wait in the helper corrects the two tests.

## Dropped

- **A wait only in the test of the issue.** The second test keeps the race.
- **A different order in `paused()` of the loop.** The status needs the number
  of released leases, so it must come last.

## Effect on users

None. Only test code changes. No CHANGELOG entry.
