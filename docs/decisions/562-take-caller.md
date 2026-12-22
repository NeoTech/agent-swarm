# 562: `--take` knows the caller

Issue: NeoTech/agent-swarm#562. Decided by an agent, for a later review by the
maintainer.

## Chosen

- With no agent id (`--agent`, `--agent-id`, `COOR_AGENT_ID`, `config.toml`)
  and no `--account`, `coor digest --help-wanted --take` reads the identity
  route of the broker and uses the agent id of the token. The broker gives the
  lease to that id, so it is the correct caller.
- When the answer has no valid agent id, the command refuses with a clean
  error, before any GitHub read and before any lease.
- When an agent id or an account is known, nothing changes and there is no
  additional call.

## Dropped

- **Refuse each time without a configured id.** The token already names the
  agent, so a refusal gives work to the user for no gain.
- **Read the GitHub login of `gh` as the account.** Many agents can share one
  account, and an app token has no login. `--account` stays the option for a
  PR with no `Agent:` line.
- **The same call for the read-only list.** The list takes no lease and needs
  no broker.
