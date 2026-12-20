# A message rate for each web console login (NeoTech/agent-swarm#525)

The request is in NeoTech/agent-swarm#525. These points were not in it.
`tank-mk` took each one alone.

**Status**: proposed.

## One budget for all targets

Chosen: one login has 60 stored messages in one minute for each channel, and
each target counts. The number is the default `messages_per_minute` of a
console token, read from `defaultLimits`, so the two cannot differ.

Dropped: a separate budget for each target. A login could then send 60
messages to each agent, and the total would have no limit.

## A retry of a stored message is free

Chosen: the check comes after the retry check, as for the limit of fleet
broadcasts. A person whose answer was lost can learn that the message is in
the log, also at the limit.

Dropped: the check in `Gate.sendRefusal`, which the issue suggests. It runs
before the retry check, so it would refuse such a retry.

## A small table of its own

Chosen: the table `web_send_rate` in the channel object, with one row for
each user. The count is in the transaction that stores the message. A count
deletes the rows of ended windows.

Dropped: a row in the table `tokens`. A web login is not a token, and the
token list and the revoke would show it.
