# The queue client does not compare the lease agent with config.toml

Status: proposed - waits for the maintainer.

## Chosen

- `coor queue <kind> next` and `check` do not compare `answer["agent"]`
  with the `agent_id` of `config.toml`. The client still checks the
  shape of the answer, the PR, the head, the base, the kind and the
  lease generation (`check_answer`).
- The broker is the one owner check. It binds each queue entry to the
  agent of the token (`c.agent` in `worker/src/workflow_desk.ts`).
  `next` takes or returns only entries of that agent. `check` and
  `release` refuse with `not_holder` (exit 4) when the token agent does
  not hold the PR, head and lease.

## Why

- After `coor login`, the token agent is `gh-<id>`. The `agent_id` of
  `config.toml` is free text, for example `sarges_merger-1`. The two
  names are different for the same agent, so the old compare refused a
  valid lease with exit 1.
- The client cannot know the token agent without a second request. The
  broker already makes the decision with the token, and
  `worker/test/workflow.test.mjs` pins it ("check and release need the
  same agent, PR, head and lease generation").

## Dropped

- Compare with the token agent from `GET identity`: one more request
  for each `next` and `check`, and no new safety, because the broker
  makes the same check.
- A `coor doctor` warning that names the two agents: out of the queue
  code path of this fix. It can be a follow-up issue.
