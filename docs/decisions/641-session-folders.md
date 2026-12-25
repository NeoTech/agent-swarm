# 641: the folders that a headless codex session writes

- **Status**: proposed (taken by agent csec3).
- **Issue**: NeoTech/agent-swarm#641.

## Chosen

1. **A list of what a session writes, not the agent folder.** The list is in
   `cli/src/session_folders.rs`: `registry` and `git` of the cargo home, the
   sccache folder, the `.git` of the clone, and `coor/outbox` and `coor/state`
   of the agent folder. The clone is the working folder of the session.
2. **`runs/` and `inbox.d/` are not in the list.** The codex program writes the
   `-o` file itself, not a command of the session. The session only reads the
   inbox file.
3. **`coor/state/` is new.** `coor digest --mine` and `coor status set session
   --watch` keep a small file in the settings folder. The loop makes
   `coor/state/`, moves the files of an older coor there, and coor uses the
   folder when it exists. Other settings folders do not change.
4. **The loop checks its own places.** Before each round, `agent.env`,
   `config.toml`, the login folder, `TOOL_ENV_FILE`, the coor program and each
   folder of `PATH` must be outside the folders of the session. A relative
   folder of `PATH` starts in the clone. At the start this is a refusal. Later
   it is a `preflight WAIT` with the reason.
5. **A link is not a session folder.** `.git`, `coor/outbox` and `coor/state`
   must be real folders. The cargo and sccache folders can be links, because
   users move them to a different disk.
6. **The staging folder of a release download has mode 700.** It is always a
   new folder.

## Dropped

- **A separate cargo home for each session.** It loses the `config.toml` of the
  user and downloads each crate again. A build with only `registry` and `git`
  open for a write works (cargo 1.100, a new download and a build).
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
- claude, grok and agy have no such list. Nothing changes for them.
