# 378: the login folder and the token hand-over of `coor agent init`

Issue: NeoTech/agent-swarm#378. Refs #328, #377.

## Chosen

- Add the option `--tool-config-dir <dir>`. It sets `TOOL_CONFIG_DIR` in
  `agent.env` to the real path of `<dir>`. It replaces an old value.
- The preflight of `init` gets the login folder in the variable of the tool
  (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`). The usage check reads the login of the
  agent. The value is the `TOOL_CONFIG_DIR` that `agent.env` will hold.
- Add the option `--token-file <file>`. It reads the `token` line of the file
  that `coor token issue --out` writes. The file must have mode 600. The token
  is checked with the broker as for `--token-stdin`. The two options exclude
  each other. Both are refused with `--check`.
- The quick start of `docs/agent.md` shows both, with a host that has several
  logins as the example.

## Why

The issue offers a flag or a docs edit for each item. A flag removes the manual
edit of `agent.env`, which is easy to forget, and it lets `init` run the
preflight on the right login in one run. The file reader reuses the check
of file mode of `credentials`, so no new rule for secrets exists.

## Dropped

- Docs only. The preflight would still print `READY` for the wrong account.
- Reading `CLAUDE_CONFIG_DIR` of the shell for the preflight. The shell can
  hold a different login than the agent. `agent.env` is the record.
- A flag for grok and agy login folders. Their tools have no known variable,
  so the usage check cannot be moved. The docs say this.
