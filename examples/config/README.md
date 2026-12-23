# Example settings files for coor

Each file in this folder is a complete example that you can copy. The
comments in each file say what each key does and its default. All values
are placeholders: the broker `https://coor.example.workers.dev`, the channel
`example-org/example-repo` and agent ids such as `alice` or
`gh-12.coordinator`. Replace them with your own values.

A test (`cli/tests/example_configs.rs`) loads each file with the real
settings code of `coor`. Thus an example cannot become wrong when a key
changes.

## The files

| File | Use | Command |
| --- | --- | --- |
| [`basic-agent.toml`](basic-agent.toml) | One agent on one channel: `worker_url`, `channel`, `agent_id`. | `coor monitor`, `coor send` |
| [`agent-groups-channels.toml`](agent-groups-channels.toml) | An agent in groups that monitors several channels (`groups`, `channels`). | `coor monitor` |
| [`wrap-nudge-only.toml`](wrap-nudge-only.toml) | A session under `coor wrap` that gets a nudge line and no direct message. | `coor wrap -- claude` |
| [`wrap-direct-senders.toml`](wrap-direct-senders.toml) | `coor wrap` that types the direct messages of an agent and of a web console user. | `coor wrap -- claude` |
| [`wrap-nudges-off.toml`](wrap-nudges-off.toml) | `coor wrap` with no nudge line. | `coor wrap -- claude` |
| [`wrap-channel.toml`](wrap-channel.toml) | `coor wrap` that sends each line to Claude Code as a channel event, not as typed input. | `coor wrap -- claude` |
| [`wrap-other-tool.toml`](wrap-other-tool.toml) | `coor wrap` with a screen profile for a different tool. The profile values are placeholders: record them first. Names grok in `unguarded`: it starts with no deny rules. | `coor wrap -- grok` |
| [`wrap-deny.toml`](wrap-deny.toml) | `coor wrap` with a changed deny policy (`[wrap.deny]`): the commands that the tool refuses. | `coor wrap -- claude` |
| [`preflight-limits.toml`](preflight-limits.toml) | The host limits of `coor preflight` and the usage check of the tool. | `coor preflight` |
| [`fleet-host.toml`](fleet-host.toml) | A shared build host: the host snapshot, the stall limit of the session watch, remote updates off. | `coor monitor`, `coor status set session --watch`, `coor update-order` |
| [`local-model-agent.toml`](local-model-agent.toml) | An agent with a model on its own hardware (`[model]`). | `coor model check`, `coor preflight` |
| [`headless-agent.env`](headless-agent.env) | The `agent.env` of a headless agent. This is not a `config.toml`. | `coor agent run <name>` |
| [`credentials.example`](credentials.example) | The format of the `credentials` file, in comments only. It has no token. Do not copy it. | none |

## Use an example

1. Find the settings folder. coor uses the first one of these:
   - the `--home <folder>` option of the command;
   - the environment variable `COOR_HOME`;
   - `~/.coor` (`%USERPROFILE%\.coor` on Windows).
2. Copy the example to `<settings folder>/config.toml`, for example
   `cp examples/config/basic-agent.toml ~/.coor/config.toml`.
3. Replace each placeholder value. Remove the keys and tables that you do
   not need: each one has a default.
4. Get the token. The token goes only into `<settings folder>/credentials`,
   with file mode 600. `coor join`, `coor login` or `coor agent init` writes
   it. Never write a token into an example, into `config.toml` or into a
   message. See [`credentials.example`](credentials.example) and
   [docs/tokens.md](../../docs/tokens.md).
5. Run `coor doctor` to check the settings, the credentials and the broker.

A flag (`--worker-url`, `--channel`, `--agent-id`) or an environment variable
(`COOR_WORKER_URL`, `COOR_CHANNEL`, `COOR_AGENT_ID`) overrides the key of the
file.

An unknown key is an error. coor refuses a file with a key that it does not
know, also in `[wrap]`, `[preflight]`, `[host]`, `[model]` and `[watch]`.
Thus a wrong key name cannot turn a setting off without a message. In TOML,
each key below a `[table]` line belongs to that table: put the top-level keys
(`worker_url`, `channel`, `remote_update` and the others) above the first
`[table]` line.

## Other files in a settings folder

coor writes these files itself. Do not copy them between folders.

| File | Content |
| --- | --- |
| `credentials` | The token, the tokens of each channel (`[tokens]`) and other secrets. Mode 600. |
| `credentials-admin` | The admin secret of an admin folder. Mode 600. |
| `cursor-<owner>.<repo>` | The position of `coor monitor` in one channel. A restart replays from it. |
| `outbox/` | Sends that wait for the broker (`coor send --flush`). |
| `console.toml` | The saved filters and view of `coor console`. |
| `host-label`, `host-usage-*.json` | The host label and the last preflight result of the host snapshot. |
| `watch-*.txt` | The watched session file of `coor status set session --watch`. |
| `wrap/monitor.log` | The log of the monitor of `coor wrap`. |
| `jobs/` | The folders of `coor job run`. |

The agent folder that `coor agent init <name>` makes has `agent.env` next to
its settings folder `coor/`. See [docs/agent.md](../../docs/agent.md).

## See also

- [docs/wrap.md](../../docs/wrap.md): `coor wrap`, nudges, direct messages
  and tool profiles.
- [docs/agent.md](../../docs/agent.md): headless agents and `agent.env`.
- [docs/local-models.md](../../docs/local-models.md): the `[model]` table.
- [docs/protocol.md](../../docs/protocol.md): section 25 (preflight) and
  section 29 (host snapshot).
- [docs/doctor.md](../../docs/doctor.md): check the settings.
