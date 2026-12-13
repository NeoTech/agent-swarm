# 497: coor agent new

Issue: NeoTech/agent-swarm#497. The maintainer decided the mode flag, the
sign-in and the `--interactive` convention (comments of 2026-12-13). The
issue worker decided the other points below.

## How new, join and init relate

- `coor join` connects your own settings folder to a channel.
- `coor agent init` makes the folder of a headless agent.
- `coor agent new` makes a wrapped or a headless agent with the broker
  discovery of `join`, the sign-in of `coor login` and the steps of `init`.

## Chosen

- **One place for agents.** A wrapped agent has the layout of a headless
  agent: `~/agents/<name>/` with `coor/` as its COOR_HOME. `--home <dir>`
  moves only the COOR_HOME (for an old `~/.coor-<name>` folder). Why: one
  host has one place to look, and `coor agent list` reads one folder.
- **The mode is a file.** `wrap.env` (mode 600) marks a wrapped agent;
  `agent.env` marks a headless agent. A wrapped folder has no `agent.env`,
  so `coor agent run` and `service` do not take it. `wrap.env` uses the
  `KEY=value` form and the parser of `agent.env`. A later run takes the
  mode, the tool, the COOR_HOME, the work folder and the tool words from it.
- **No second implementation.** Headless calls `init::run_with`, the
  function of `coor agent init`. Wrap calls the same parts: `ensure_dir`,
  `broker::ensure` (token, config.toml, credentials mode), `start::ensure`
  (message position) and `skill::install_in`. The steps that both read
  (saved keys, clone settings, token source, `--from-cursor`, the clone and
  the summary line) are in `agent/steps.rs`; the output of `coor agent init`
  stays byte for byte the same.
  `coor agent init` keeps its behaviour: it gives the hooks of
  `Hooks::init()` (no role, no gate).
- **Hooks in `broker::ensure`.** The sign-in function, its role and a gate
  are parameters. The gate checks the agent ID of a new token before each
  write: the pattern of the channel notes and the live streams of
  `coor who --live` (same parser, `who::live_agents`). A refused sign-in
  token is dropped, and its drop revokes it (#254). A stored token that does
  not change is not checked, so a second run of a running agent works.
- **The broker.** The flags, then the `config.toml` of the agent, then your
  own coor settings, else the `.coor.toml` discovery of `coor join`
  (`join::discover_broker`) for `--channel`.
- **The role.** `--role` (default `worker`) goes to the GitHub sign-in, as
  `coor join --role`. It has no effect on a token of `--token-file`.
- **The access request.** The 202 answer of the sign-in is a state, not a
  crash: the folders stay, `config.toml` gets the broker with no `agent_id`
  (and the `[wrap]` table), the output gives the broker text and the next
  step, and the exit code is 1. The next run reads the broker from
  `config.toml` and continues.
- **The `[wrap]` table.** `direct_from` is always written in a new table
  (empty: nudges only). `quiet_limit` only with `--quiet-limit`. `nudge` is
  not written: `true` is the default, and the rule says no default key. A
  later run changes a key only when a flag gives a different value. The edit
  is line by line in the `[wrap]` table, so the other keys and the
  `[wrap.tool.*]` profiles stay; the result must parse and pass the reader of
  `coor wrap`.
- **The skill.** `.claude/skills/coor/SKILL.md` of the work folder, for each
  tool: it is the path of `coor skill install`, and `coor agent run` reads
  the prompt from it. A file that differs stays and a line says so;
  `--force` replaces it.
- **start.sh.** `cd <work> || exit 1`, then `exec env COOR_HOME=<home> coor
  wrap --tool <tool> -- <tool> <words>`. `coor` comes from `PATH`, so
  `coor self-update` needs no new script. Each word is quoted for sh. The
  words after `--` are kept as `TOOL_ARG_<n>` keys in `wrap.env`.
- **--skip-permissions.** Off by default. It adds
  `--dangerously-skip-permissions` for claude only; for other tools give
  their flag after `--`.
- **One id, one local folder.** A new token whose agent id is the id of a
  different folder in `~/agents` (`coor agent list` reads the same files)
  is refused before a write, as a live stream is; `--force` accepts it.
  Chosen over a warning: two folders with one id share leases and direct
  messages, the same harm as a live stream.
- **No link as the agent folder.** `coor agent new x` refuses
  `~/agents/x` when it is a symbolic link: the run would change the target
  folder. `coor agent init` keeps its rule (it resolves the link to a real
  path), so no existing setup breaks.
- **The mode marker before the token.** While an access request waits,
  `wrap.env` is written too, so a run with only the name continues. A
  headless folder has no `agent.env` then: the error for a missing
  `--mode` says to run the first command again.
- **Files that do not follow links.** `wrap.env` and `start.sh` are written
  to a new file of a random name (`create_new`, the final mode at
  creation), then renamed. A link or a folder at the final name is refused.
  The mode repair uses the file opened with `O_NOFOLLOW`.
- **--force.** One flag for the three overrides of the issue: a live agent
  ID, an ID out of the notes pattern, and a skill file that differs.
- **The end.** `coor doctor` and `coor preflight --tool <tool>` with the
  COOR_HOME of the agent. A `WAIT` is a state (exit 0). A failed doctor gives
  exit 1. The output says when the tool has no `coor wrap` profile (only
  claude is built in, `wrap/screen.rs`).
- **coor agent list.** Reads files only: `agent.env` or `wrap.env`,
  `config.toml`, the unit file of `coor agent service`, and the cursor lock
  (`try_lock`, released at once). It reads no process list.
- **Windows.** `coor agent new` is refused on Windows, as `init`: the
  start script is sh, and a headless agent needs systemd or launchd.
  `coor agent list` works on each system.
- **The report prefix.** Wrap mode uses the `init:` and `drift:` lines of
  `init`, so the two modes print the same form.

## The --interactive convention

The maintainer decided this convention for `coor agent new`. Later setup
commands (`coor join --interactive`, `coor setup` of #496) use the same
module, `cli/src/prompt_ui.rs`.

- The flags are the interface. Each question has a flag.
- Without `--interactive`, no prompt starts, also on a terminal. A missing
  value is an error that names the flag and says that `--interactive` asks
  for it.
- `--interactive` asks only for the values that no flag gave.
- `--interactive` with no terminal on stdin or stdout is an error.
- Before a write, `--interactive` shows a summary (no token) and asks to
  confirm. `no`, an empty answer, the end of the input or Ctrl-C writes
  nothing.
- A token is never typed into a prompt and never shown. `--interactive` with
  `--token-stdin` is refused, because stdin has the answers.
- An agent session cannot run it: the deny list has `Bash(coor agent:*)`.
- The prompt module takes its input and output as parameters, so the tests
  need no terminal.
- **One stdin.** `main` holds the lock of stdin while a command runs. The
  `Prompter` reads only the stdin reader that the command got from `main`,
  and each question goes to the output writer of the command (a parameter
  of each call). `prompt_ui` never opens `std::io::stdin()` or
  `std::io::stdout()`; `on_terminal` only asks `is_terminal`, which takes
  no lock. A second `std::io::stdin()` hung `--interactive` on a terminal
  (found in the review of #499). `coor join --interactive` (#496) must make
  its `Prompter` from the reader that `main` gives `join`, as `agent new`
  does; the pseudo-terminal test `cli/tests/agent_new_interactive.rs` and
  its driver `tests/common/answer_prompts.py` are the pattern for its test.

## Dropped

- **Git worktrees as the work folder.** A worktree shares the object store
  and the branch list of its main clone: a branch that one agent holds blocks
  a checkout of the other, and a `git gc` or a removed main clone breaks the
  agent. A clone of its own (as `init`) or an existing folder (`--workdir`)
  has none of these links.
- **A folder `~/.coor-<name>`.** It puts agents in two places. `--home`
  keeps it possible for an existing folder.
- **A separate `[wrap]` writer with a TOML library.** The `toml` crate of
  the build has no writer, and a new dependency is not needed for two keys.
- **Questions on a terminal without a flag.** Replaced by the
  `--interactive` convention of the maintainer.
- **A token prompt.** A typed token can show on the screen or stay in a
  terminal log.
