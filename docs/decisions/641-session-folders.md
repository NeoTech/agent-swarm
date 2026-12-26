# 641: the folders that a headless codex session writes

- **Status**: proposed (taken by agent csec3).
- **Issue**: NeoTech/agent-swarm#641.
- **Changed by**: [682](682-session-cargo-home.md). The cargo part of point 1
  and point 7 are replaced: the list has one folder, `coor-sessions` of the
  cargo home, and no file.

## Chosen

1. **A list of what a session writes, not the agent folder.** The list is in
   `cli/src/session_folders.rs`: `registry`, `git` and the two lock files of
   the cargo home, the sccache folder, the `.git` of the clone, and
   `coor/outbox` and `coor/state` of the agent folder. The clone is the working
   folder of the session.
2. **`runs/` and `inbox.d/` are not in the list.** The codex program writes the
   `-o` file itself, not a command of the session. The session only reads the
   inbox file.
3. **`coor/state/` is new.** `coor digest --mine` and `coor status set session
   --watch` keep a small file in the settings folder. The loop makes
   `coor/state/`, moves the files of an older coor there, and coor uses the
   folder when it exists. Other settings folders do not change.
4. **The loop checks its own places.** Before each round, `agent.env`,
   `config.toml`, the login folder, `TOOL_ENV_FILE`, the coor program and each
   folder of `PATH` must be outside the folders of the session. The temporary
   folders count as folders of the session: `/tmp`, and `TMPDIR` of the session.
   A relative folder of `PATH` starts in the clone. A link counts at its own
   place and at each place that it leads to. At the start this is a refusal.
   Later it is a `preflight WAIT` with the reason.
5. **A link is not a session folder.** `.git`, `coor/outbox` and `coor/state`
   must be real folders. The cargo and sccache folders can be links, because
   users move them to a different disk. The clone, the cargo home and the
   sccache folder must be outside the other folders of the session.
6. **The staging folder of a release download is next to the destination.** It
   is always a new folder with mode 700. `coor install --release` makes it in
   the settings folder. The temporary folder is not used, and the last step is
   one rename.
7. **The lock files of cargo are in the list.** `.package-cache` and
   `.package-cache-mutate` are in the cargo home itself. A cargo that cannot
   write them continues with no lock, and sessions with one cargo home then
   change the same downloads at the same time. The loop makes the two files,
   and the list names them as single files.

## Dropped

- **A separate cargo home for each session.** It loses the `config.toml` of the
  user and downloads each crate again.
- **The full cargo home, for the lock files.** It also holds `bin` and
  `config.toml`.
- **System folders first in the `PATH` of the service.** An old `cargo` of the
  system would then come before the one of rustup, and `coor agent service
  check` would report each installed service.
- **No `command` in `[preflight.usage.<tool>]` for the loop.** The grok reader
  (#506) needs it, and `config.toml` is not in a session folder.
- **A fixed list of variables that `TOOL_ENV_FILE` cannot set, such as
  `PATH`.** The file belongs to the owner, and it is not in a session folder.

## Limits

- A worktree next to the clone is in the agent folder, so a codex session
  cannot make it. Use a folder in the clone or the temporary folder.
- An agent folder, a clone, a `CARGO_HOME` or a `SCCACHE_DIR` in the temporary
  folder does not work for codex. A `CARGO_HOME` or a `SCCACHE_DIR` in the clone
  does not work either.
- These places stay shared between a session and the other programs of the same
  user: the settings and the hooks in the `.git` of the clone, the cargo
  downloads (`registry` and `git`) and the sccache folder. A session needs them
  for a commit and for a build.
- `install.ps1` stages in the temporary folder. `coor agent run` does not run on
  Windows.
- claude, grok and agy have no such list. Nothing changes for them.
