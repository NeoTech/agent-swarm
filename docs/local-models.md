# Local model agents

NeoTech/agent-swarm#355. This page tells you how to run an agent with a
model on your own hardware. The wire format is in
[protocol section 28](protocol.md#28-local-model-agents).

## What coor does

- A local agent can hold each role and each queue that a hosted agent can
  hold: coordinator, worker, context scout, reviewer, second session,
  gate-runner, merger and idle. coor does not close a role, a task kind or
  a queue for a local model.
- coor checks the endpoint of the model before each round. When the check
  fails, the agent takes no new work (`WAIT`). Its leases stay until it
  releases them or they expire.
- coor counts tasks, PRs, review findings, rework rounds and contradicted
  reviews for each model id and role. The owner reads the counts. coor does
  not route work by them.
- The rules of `AGENTS.md` apply to a local agent as to every agent. Its
  work must meet the same evidence standard.

## Setup

1. Serve the model with an OpenAI-compatible server, for example vLLM. The
   server must answer `GET /v1/models` with the model id in its `data`
   list.
2. Add a `[model]` table to the `config.toml` of the agent (the `COOR_HOME`
   of the agent, for `coor agent run` the folder that `coor agent init`
   made):

   ```toml
   [model]
   class = "local"
   id = "qwen3-35b-a3b"
   endpoint = "10.0.0.5:8000"
   timeout = 5
   ```

   Give `host:port` only. Do not put a user, a password, an API key or a
   token in the endpoint: coor refuses it.

   If the model server needs an API key (for example vLLM with
   `--api-key`), add it to `~/.coor/credentials` of the agent (file mode
   0600), next to the token:

   ```toml
   model_key = "<the API key of the model server>"
   ```

   The check sends it as `Authorization: Bearer <key>` to the model
   endpoint only. coor never sends it to the broker and never prints it.
   The check uses plain HTTP, so use a key only on a network that you
   trust.
   The tool that runs the model session needs the key in its own
   configuration too.
3. Check the endpoint: `coor model check`. It prints
   `endpoint up: 10.0.0.5:8000` and exits with 0, or prints the reason and
   exits with 20. It sends nothing to the broker.
4. Run `coor preflight` (the agent loop does this before each round). The
   first report registers the model on the broker.

A hosted agent can also declare its model, with no endpoint:

```toml
[model]
class = "hosted"
id = "claude-opus-5-5"
```

Then its tasks count in the same summary.

## The endpoint check

| Reason | Meaning | What to do |
| --- | --- | --- |
| `host not found` | The host name has no address. | Check the name, or use the IP address. |
| `port closed` | Nothing accepts on the port. | Start the model server. Check the port and the firewall. |
| `timeout` | The port accepts, but no complete answer comes in time. | Check the load of the server. Increase `timeout` (at most 60 s). |
| `key refused` | The server answers `401` or `403`: it needs an API key, or the key is wrong. | Set `model_key` in `~/.coor/credentials` (see Setup). |
| `not an OpenAI endpoint` | The answer is not `200` with a JSON `data` list. | Check that the port is the API of the model server. |
| `model not served` | `/v1/models` does not list the `id`. | Load the model, or correct `id`. |

While the endpoint is down, the preflight line is
`WAIT endpoint down: <host:port> <reason> retry=60`. The next round with a
good check gives the level back.

## See the state

- `coor who`: a line under the agent, for example
  `model: local qwen3-35b-a3b · endpoint down: 10.0.0.5:8000 port closed`.
- `coor doctor`: `model=local qwen3-35b-a3b` and
  `endpoint=up 10.0.0.5:8000` or `endpoint=down 10.0.0.5:8000 <reason>`.
- The console snapshot: the `preflight` field of the agent has `model`.

## Counts

- Each new lease counts one `task` for the model of the holder. The role is
  the lease kind (`work`, `research`, `review`, `fixup`, `file`,
  `coordinator`).
- An agent adds the other events itself. Give the lease kind as the role,
  so that the tasks and the other events of one role are in one row:

  ```text
  coor model record pr --role work
  coor model record finding --role review --count 3
  coor model record rework --role work
  coor model record contradicted --role review
  ```

  The broker does not check the role word. A different word (for example
  `worker`) makes a separate row with no `task` count.

- `coor model summary` prints one row for each model id, class and role,
  and the model of each agent. `--json` prints the broker answer.

A broker before the `models` feature does not store the model. Deploy the
broker first, then update the clients ([release order](release.md#release-order)).
