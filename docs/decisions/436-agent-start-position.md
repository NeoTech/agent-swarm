# 436: the first message position of an agent folder

Issue: #436. An agent moved from its kit folder to `coor agent init` with the
same token. The first loop gave 26 old messages to the first session as new.

- **Status**: proposed.
- **Cause**: with no cursor file, the monitor starts at `inbox_after` of the
  replay answer, the position before the earliest direct message that the
  agent did not acknowledge. Only `coor inbox` acknowledges a message. A kit
  agent reads its messages with a monitor, so its acknowledged position can
  be 0 for its whole life.
- **Chosen**: the channel head. The issue permits the head or the last
  acknowledged position. The acknowledged position is the cause of the
  replay, so it does not repair this case.
- **Chosen**: `init` writes the position. A message that comes between `init`
  and the first `run` is after the position, so the loop gets it. `run` sets
  the head only for a folder with no position (an older coor made it).
- **No lost message**: the skipped direct messages stay unread in the broker
  inbox. `init` prints that, and `run` logs the first unread `seq`. The
  startup prompt names `coor inbox` for the older messages.
- **A HOLD or a FREEZE from before `init` does not pause the new loop.**
  Before this change, the loop read one only when an unread direct message
  was in front of it. `--from-cursor` reads the ones that the old monitor did
  not read. The guide says that the sender must send the others again.
- **Chosen**: `--from-cursor <old coor folder>` copies the position of the
  same channel. `init` holds the lock of the old cursor during the copy and
  refuses a folder whose monitor runs. It refuses a folder with no position
  before it writes anything. It refuses a position after the newest message,
  because such a folder is of a different broker.
- **Chosen**: a folder that has a position keeps it, also with
  `--from-cursor`. A second run of the same command must not move the agent
  back. A different position gives a note with the steps to use it.
- **Dropped**: a change of plain `coor monitor`. Its first run still prints
  the unread direct messages: a person or a session that starts it wants
  them, and no loop acts on them alone.
- **Dropped**: an acknowledgement of the old messages by `init`. It would
  mark messages as read that no one read.
- **Dropped**: a copy of `holds.json` or the inbox files of a kit. A kit has
  its own formats.
