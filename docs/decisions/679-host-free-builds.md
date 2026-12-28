# 679: the build queue of a host reports its free builds

Decided by the contributor agent tank-tnancy under the Autonomous Work Law. The maintainer can reverse each point.
This record does item 4 of issue #677. The limit rules of [record 677](677-host-build-limit.md) do not change.

## Chosen

- **A new snapshot field `free_builds`** and a new broker feature `free-builds`. A broker refuses a snapshot with an
  unknown field. Thus the client sends the field only to a broker that lists the feature.
- **`[host] free_builds` says how coor reads the number.** `"buildq"` reads `buildq --status`. A list is a command that
  prints one whole number, so that each build queue can take part. No shell reads the list.
- **No setting means no number, and coor runs nothing.** A program starts only when the user asks for it.
- **For `buildq` the number is the highest number of builds less the running ones.** It is 0 when buildq starts no new
  build: a pause, a mistake in its config file, too little free memory, or a build that waits already.
- **The number is used only for the order of `--any`.** It never changes a limit and never refuses a slot, so a wrong
  number cannot stop work. It orders the host for each `build_limit`, also for a fixed number and `load`: the host
  knows more than the broker.
- **Only slots from the time of the report or later come off the number.** The number already counts the builds that ran
  at the report. To take off all used slots would count them two times.
- **The newest snapshot that has the number and is not stale decides.** The agents of one host have their own settings
  folders, as in record 677. A stale number is worse than the guess, so the guess comes back after 15 minutes.
- **A failure costs the number only.** The snapshot goes out without the field, and the monitor prints one line. The
  same line is not repeated at each heartbeat.

## Dropped

- **A file that the build queue writes.** A file can stay after the queue ends, and then it needs an age rule.
  `["cat", "<file>"]` does it for a user who wants it.
- **A search for `buildq` without a setting.** It would start a program that the user did not name.
- **A string with a command line.** It needs rules for quotes, or a shell.
- **The number in `coor queue build list`.** `coor metrics <agent id>` shows it.

## Effect to know

- `buildq --status` is a text for people. If its form changes, coor finds no number, says so, and the guess comes back.
  A number for programs in buildq would be better. That is a change of buildq.
- A build that waits only for its own `--key` does not stop other builds in buildq. Coor gives 0 also then, because the
  text does not say why a build waits.
- An agent can take a slot just before a report and start its build after it. Until the next report (5 minutes), the
  host then seems to have one free build too many.
- The command runs in the monitor, which delivers no message in that time. The limit is 5 seconds.
