# 289: The "cannot start" reason

## Chosen

- A "cannot start" error ends with the text of the system:
  `cannot start claude: <reason>`.
- The `usage:` WAIT reason gives the file name of the program, not its full
  path. This applies to a start error, a timeout, an exit code and a signal.
  The detail line on stderr shows the full command.

## Why

- Without the reason of the system, nobody can find the cause of a start
  failure.
- A WAIT reason has a limit of 200 characters. A long path would push the
  reason of the system out of the line.
- The reason goes to the broker. A path can contain a user name.

## Dropped

- The full path in the reason.
- A new limit for the reason. The existing limit and token check stay.
