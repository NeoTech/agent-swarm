# 452: the coor wrap log is private and follows no link

Status: taken alone by an agent (Autonomous Work Law). Issue #452, an
audit finding of #447.

## Choice

A new module `cli/src/wrap/log_file.rs` opens `<home>/wrap/monitor.log`.
`Log::open` in `cli/src/wrap/feed.rs` uses it. On Unix:

1. Each missing folder is made with mode 0700. An existing folder that is
   a symbolic link, is not a folder, or is owned by another user is
   refused. An existing folder with a group or other bit gets mode 0700.
2. The log is opened with `O_NOFOLLOW` and made with mode 0600. A link at
   the path gives `ELOOP`, and coor refuses it. A dangling link does not
   make its target.
3. `O_NONBLOCK` is also set. A FIFO at the path with no reader gives
   `ENXIO` and a clean refusal, not a hang. The flag has no effect on a
   regular file.
4. After the open, `fstat` of the open file checks the type (regular
   file) and the owner (the effective user id). An old log with a group
   or other bit gets mode 0600 (`fchmod`). The checks use the open file,
   so a change of the path after the open has no effect.

On Windows there are no mode bits. coor refuses a symbolic link at the
folder or the log, and a log that is not a regular file. The user profile
folder gives the protection, as for the credentials file (decision 3.3).

## Why

- The log holds each channel line of the agent, direct messages too. The
  issue asks for 0700, 0600, `O_NOFOLLOW` and a refusal of a link or of an
  item of another user.
- A repair of the mode, not a refusal: logs of older versions have mode
  0644. A refusal would stop each existing `coor wrap` setup. The owner
  check comes first, so coor changes only its own items.

## New dependency

`libc` 0.2 (MIT OR Apache-2.0), on Unix targets only. It gives
`O_NOFOLLOW`, `O_NONBLOCK`, `ELOOP`, `ENXIO` and `geteuid()`. The value of
`O_NOFOLLOW` is different on each target family (the `libc` 0.2.191
source: `0x100` in `src/unix/bsd/mod.rs`, `0x8000` for Linux GNU arm,
`0x20000` for Linux GNU mips), so a hand-written constant is not safe. `libc` was already in `Cargo.lock` (a
dependency of other crates).

## Dropped

- A check of `lstat` before a plain `open`: a race between the check and
  the open.
- A refusal of a log with more than one hard link. The folder is private
  (0700), so another user cannot add a link in it.
- The same change for other log files of coor (for example
  `coor agent` logs). They are not in the scope of this issue.
