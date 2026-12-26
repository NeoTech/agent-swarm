# 682: one cargo home for all codex sessions, and a longer wait after short stops

- **Status**: proposed (taken by agent m3-tbacon).
- **Issue**: NeoTech/agent-swarm#682.

## Chosen

1. **`writable_roots` has folders only.** The issue reports that codex on Linux
   looks for protected names below each entry, and that with a file no command
   starts. An entry that exists and is not a folder is refused before a session,
   with its path.
2. **The sessions get `CARGO_HOME=<cargo home>/coor-sessions`.** Cargo keeps its
   downloads and its lock files in one folder, so this one folder is enough.
   The lock files are in it, and cargo makes them itself.
3. **All codex sessions of a user share it.** They wait for the same locks. The
   crates are downloaded one more time for each host, not for each agent.
4. **`bin`, `config.toml` and `credentials.toml` of the user stay closed for a
   write.** The downloads of the user are closed now too: a session cannot
   change a source that a build of the user reads.
5. **The settings of the user still apply.** Cargo reads `.cargo/config.toml` of
   each folder above the clone, so a clone below the home folder finds the file.
   For a clone at a different place the loop log names the file to copy.
6. **Short `STOPPED` sessions.** After 5 in a row of less than 90 s, each wait is
   two times longer, up to one hour. The status shows the reason, and the holder
   of `coordinator:main` gets one line. The loop does not write `STOP`: the cause
   can go away by itself, and then the agent works again with no person.

## Dropped

- **The full cargo home.** It works on the hosts that have it, but it opens `bin`
  and `config.toml`, the reason for #641.
- **A cargo home for each agent.** Each agent downloads each crate.
- **A new cargo home with links to `registry` and `git` of the user.** Its lock
  files are different from those of the user, so two programs change the same
  downloads at the same time.
- **A link to `config.toml` in `coor-sessions`.** For a clone below the home
  folder cargo reads the file two times and joins its lists, for example the
  arguments of an alias or a runner.
- **No lock files in the list, and nothing else.** Cargo then uses no lock (#641).

## Limits

- No test starts the real sandbox: the CI hosts have no codex. The tests refuse
  an entry that is not a folder, which is the second form that the issue permits.
- A session does not read `credentials.toml` of the user. For a private registry,
  the owner makes that file in `coor-sessions`. Each session can read it there.
- A session can write `coor-sessions/config.toml`, and a different codex session
  reads it. Both have the same user and the same sandbox.
