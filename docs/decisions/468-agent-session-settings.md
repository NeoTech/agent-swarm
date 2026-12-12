# 468: model, tool environment and focus file of `coor agent run`

Issue: NeoTech/agent-swarm#468. Taken alone under the Autonomous Work Law of
AGENTS.md.

## What was chosen

- **MODEL.** The key existed (#330) and went to the four tools with the check
  of each tool (grok: `grok-` only; agy: a Claude or GPT model needs
  `AGY_ALLOW_CLAUDE_GPT=1`). The check moved to one function,
  `tool_session::checked_model`, so that the session and
  `coor agent init --check` use the same rule. The plan of a session now
  records the model that runs. `runs/sessions.tsv` and the `session start`
  line show that model, not a value that the tool did not take.
- **TOOL_ENV_FILE.** A file in the `agent.env` format, read with the same
  parser (`AgentEnv::parse`). The parser errors name the line and the key,
  never the value. The variables go only into the session command, after
  the variables of coor. They do not go to the loop or to `coor preflight`:
  the issue says "the tool's environment only".
  - The file must have no group or other permission (mode 600 or 400).
    0400 is accepted because it is stricter than 600.
  - Refused keys: `COOR_*` (the loop sets them), the login folder variable
    of the tool (`TOOL_CONFIG_DIR` sets it), the session markers of each tool
    (coor removes them), and, for grok and agy, the API key variables. Those
    tools run on the subscription login only (#330). For codex also
    `CARGO_HOME` and `SCCACHE_DIR`: the sandbox writable roots come from
    the loop environment (`codex_roots`), so a new value would point
    outside the sandbox.
  - `coor preflight` does not get the variables. Its usage check of a claude
    agent on a local server still reads the subscription login. The docs
    name `PREFLIGHT=off` as the way around it.
- **FOCUS_FILE.** UTF-8 text, at most 8192 bytes, not empty, no control
  character except a line end or a tab. It goes after the filled coor startup
  prompt, under `## Standing instructions of the owner (FOCUS_FILE)`, with
  one line that says that the rules of the startup text and the RESULT line
  stay.
- **Paths.** A full path, or a path in the agent folder. No `~` or `$`
  expansion (the `agent.env` rule).
- **A missing or bad file.** `coor agent run` refuses the start (exit 2, as
  a missing tool or login does). Before each later round the files are read
  again as the first preflight step. A bad file is a `preflight WAIT` with
  the reason, and the next try is after `IDLE_SLEEP_S`. A WAIT and not a
  self-stop: the owner can fix the file without removing `STOP`.
- **init.** Each run prints one `setting:` line for each key. With `--check`,
  a bad setting counts as a problem (exit 1). Without `--check`, the line is
  printed and init goes on: init does not own these keys.
- **soak.** The report has a `models in the window:` line with the number of
  sessions of each model. `-` (the tool default) shows as `(tool default)`.

## What was dropped

- A `TOOL_ENV_FILE` that may set any variable. A variable that coor controls
  would break the session guard (#399) or the login choice.
- A skip with a warning for a missing focus file. The issue asks for a
  preflight error.
- Values in the `init` report or the log, also masked: the keys are enough
  to check the file.
- A focus file larger than 8192 bytes. The built-in prompt limit is
  16384 bytes, and the whole prompt goes to the tool as one argument.
