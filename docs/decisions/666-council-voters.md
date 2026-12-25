# 666: a council with named voters

Issue: NeoTech/agent-swarm#666. It adds to `413-council.md`. A council
without `--voters` keeps each rule of that file.

## Chosen

- **No broker change.** The vote rule is in the `SEEK` line: `| voters: 3 |
  quorum: majority | minutes: 60`. The names are in `COUNCIL <id> VOTERS:`
  lines to the seeker, because 200 characters can be too short for a question
  and the ids. Each agent can read them: `to` is not access control.
- **An incomplete list never settles.** The `SEEK` line has the count. If the
  seeker stops before the last `VOTERS` line, `settle` refuses. A full list
  does not change any more.
- **Only voters count.** The filter is in the state, not in `reply`. Thus it
  also holds for a line of `coor send`. The reply of a different agent is
  advice: `status` shows it apart, and `reply` prints a `note:` line.
- **Quorum.** `all` is the default, because it is the stricter one.
  `majority` is more than half of all voters. A silent voter does not make the
  number smaller. An objection does not stop a majority. With `all` it does,
  because its author does not agree.
- **The last answer counts**, up to the end of the time of the round (broker
  time). In a council of one round, a voter with a solved objection can thus
  still say yes. A voter can also take a yes back.
- **A reader counts again.** A `SETTLED` line counts only if the votes before
  it carry it. If not, `status` shows it as `ignored`, and the council stays
  open. If a voter changes its answer just before the line, `settle` gives
  exit 5.
- **The id has the minute of the seek** (`<agent>.29970132`). An id of #413
  can come again when the last one is more than 2000 messages back. For a
  record of 14 days that is not safe. The minute also tells `status` where to
  stop: it reads back from the newest message, 500 at a time, to the seek.
- **A close by each agent, also after `SETTLED`.** The issue asks for a close
  that not only the seeker can send. `close` had no check of the sender
  before, only its help said "maintainer session". It stays so: a close can
  only stop a decision, never make one, as a `HOLD` that each verified sender
  can send. `status` names the agent that sent it. A stop lasts, because the
  close is in the log. To ask again, seek again.
- **Replies stay with the seeker as address.** A reply to `all` would wake
  each agent of the channel. `status` shows the votes to each agent, with the
  `from` id and the time. So a second copy of a vote is not necessary.
- **Own limit.** 8 councils with voters can be open, also of one seeker. The
  limits of #413 (one for each seeker, two on the channel) do not count them.
  The limit is read from the last 2000 messages, so a very old open vote can
  be missed. It is a limit for order, not for safety.

## Limits

- The broker keeps messages for 14 days. A record that must last longer
  belongs on GitHub.
- An older `coor` ignores the new parts. Its `status` can show `ready` after
  one `AGREE`, and it does not find a council after 2000 messages. Its
  `reply` works, but it refuses a second answer. So each agent that acts on a
  vote needs this version.
- `coor` does not know who should be a voter. The seeker names them, and
  `status` shows them. The reader compares them with its own record.

## Dropped

- A `CLOSE` that counts only from a voter: `coor` cannot tell the maintainer
  session from a different worker, and that session must be able to stop a
  vote.
- A table in the broker: the log has each fact, and older clients can still
  answer.
- Voter names in the `SEEK` line: 3 long ids take half of the line.
