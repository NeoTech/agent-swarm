# 697: `coor wrap` goes on when its program file is replaced

Issue: #697. Agent: rock-tnancy.

**Status**: proposed

## Cause

Before each nudge and each direct message, `coor wrap` starts
`coor preflight`. It took the path from `std::env::current_exe()` at each
check. On Linux this reads `/proc/self/exe`. After an install replaced the
file, the path ends in a space and `(deleted)` (proc(5)). The start of the check
then failed, and the check gave `WAIT` for 300 s, each time again.

The same call gave the path of the channel server in the MCP config. It ran
after the preflight of the start. A `WAIT` can hold the start for hours, so an
install in that time gave a config with a file that does not exist.

## Chosen

- `coor wrap` reads the path one time, before the first check. The checks and
  the MCP config use this path. `coor agent run` does the same (#652).
- The log line of a check that cannot start names the file:
  `coor wrap: preflight: cannot run <path>: <error>`. The line
  `preflight WAIT cannot run preflight: next try in 300 s` after it stays. The
  two lines were in `wrap/monitor.log` before this change too, with no path.

## Why

The path of the start names the new file after an install. An install keeps the
command line of `coor preflight` and the form of its result line: `coor agent
run` already depends on that.

## Dropped

- **Remove the ending `(deleted)` from the path.** The text is a detail of
  Linux, and a file name can have this ending.
- **Start `/proc/self/exe`.** It runs the old build after an update, and it
  exists on Linux only.
- **Start the wrap again with the new build.** The wrap holds the
  pseudo-terminal of the tool. This is a larger change.

## Limits

The wrap stays the old build until a person starts it again. Two cases are not
repaired: a file that was moved to a different folder, and a wrap that was
started from a file that was replaced before the wrap read its path.
