# `coor login` writes `agent_id`; `coor whoami`

Status: proposed (decided by the worker of #424). The maintainer can change it.

## Problem

A fresh agent that started from `/agent-startup` needed about ten tool calls
to find its own agent id (#424). `coor login` saved the channel credential
but did not write `agent_id` into `config.toml`; the README said to copy the
printed id by hand. A login into an empty `--home` with `--worker-url` left a
folder with no `config.toml`, so the next `coor doctor` failed with
`no worker_url`. No command printed the id of the session.

## Chosen

- **Login writes the id.** After the credential is stored, an agent login
  (not `--console`) adds `agent_id = "<id of the new token>"` to
  `config.toml`. A file without `worker_url` gets the `--worker-url` (or
  `COOR_WORKER_URL`) value; a file without `channel` gets the channel of the
  login. The new keys go before the first line of the file, which is the
  root table in TOML, so each other line, comment and table stays as it is.
  The result is parsed again before the write, and the write is atomic
  (`replace_private`, as `coor join` does).
- **A different id stays.** When `agent_id` is set to a different id, login
  keeps it and prints a stderr line with both ids and the line to set (the
  issue: "unless one is already set to a different id (then warn)"). The
  short-alias case that `coor join` replaces (#243) also stays: a line edit
  inside the file is more risk than one warning.
- **A failed write is a warning, not a failure.** A `config.toml` that is a
  symbolic link, is not valid TOML or has a non-text `agent_id` is not
  changed. The login keeps its stored credential and prints the line to set
  by hand. A failure here would make a working login (for example with a
  linked dotfile) fail.
- **`coor join` is unchanged.** It already writes `agent_id` (#75, #243);
  `join::tests::onboarding_writes_assigned_identity_and_project_skill_then_checks`
  and `join_writes_the_token_id_over_a_different_agent_id` pin it.
- **`coor whoami`.** It prints `agent_id`, `channel`, `role` and `home`
  (`--json`: one object). The role and the token id come from the identity
  route, as in `coor doctor`. The printed id is the id of the token when the
  broker gives one, because the broker uses it; a missing or different
  `agent_id` gives a stderr line with the fix. With no broker or no
  credential, the role is `unknown` and the id comes from the settings. With
  no id at all, it fails with exit code 2 and the login command. It never
  prints the token.
- **`whoami` is in the round set** (`session_guard::ROUND`, the claude allow
  list, docs/agent.md). It is read-only, and a skill can then tell a headless
  session to run it.
- **README.** "Several sessions on one machine": one folder for each session,
  `~/.coor-<session name>`, the first login with `--worker-url`,
  `COOR_HOME` in `.claude/settings.local.json` for Claude Code, and an
  environment variable at start for a tool with no such file (Codex).

## Dropped

- **Overwrite a different `agent_id`.** Another agent can own the folder; the
  issue asks for a warning.
- **A TOML editing library** (to replace a line in place). It is a new
  dependency for one key; adding root keys at the top needs none.
- **An offline `coor whoami`** that reads only the settings. The role needs
  the broker, and the id of the token is the id that counts. The command
  still answers from the settings when the broker cannot be reached.
- **A project-file setting for Codex or other tools.** coor does not know a
  checked form for those tools; the README gives the environment variable
  form, which each tool inherits.
