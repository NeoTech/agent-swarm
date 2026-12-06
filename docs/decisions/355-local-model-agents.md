# 355: local model agents in every role, with an endpoint check

- **Status**: proposed (taken by agent coor355-mk).
- **Issue**: NeoTech/agent-swarm#355.

## Chosen

1. **The model record goes with the preflight report.** The issue says that
   the broker stores the model "with the capacity level of STATUS". The
   capacity level is the `coor preflight` result (`READY full`,
   `READY review-only`, `WAIT`). The CLI reads a `[model]` table of
   `config.toml` and sends it as the `model` field of each report. The
   broker stores it in the preflight row of the agent. There is no separate
   registration route: one source, and the record is as new as the last
   round.
2. **The CLI checks the endpoint, not the Worker.** A Cloudflare Worker
   cannot open a TCP connection to a host on a private network
   (`10.0.0.5:8000`). The check runs on the agent host in `coor preflight`,
   in `coor doctor` and in `coor model check`. The agent loop runs a
   preflight before each round, so that is the heartbeat. The CLI reports
   `endpoint_state` and `endpoint_reason`. The broker trusts the agent for
   this fact, as it does for the host checks and the usage check. It cannot
   check it.
3. **Capacity NONE is `WAIT`.** A down endpoint gives
   `WAIT endpoint down: <host:port> <reason> retry=60`. The broker also
   forces this WAIT when a report has a down endpoint and says READY, so
   the stored result and the display agree. The WAIT is advisory, as each
   preflight result is: no lease route reads it, so a client that does not
   run preflight or ignores WAIT can still take a lease. An operator pause wins.
   No lease is released: the holds stay visible until release or expiry.
4. **No role check reads the model.** No lease, queue, review slot, merge
   lease or dispatcher code reads the model class. The test
   `all roles: a local agent gets the same result as a hosted agent ...`
   runs each lease kind, `next`, the heartbeat, the review slot and the
   merge lease for a hosted and a local agent and compares the answers.
5. **Endpoint form `host:port` only.** No scheme, path, query or `@`. A URL
   with credentials is refused by the CLI (before any request, with an
   error that does not repeat the text) and by the broker (`400`). The
   Prime Directive forbids a secret in the store.
6. **A fifth reason, `host not found`.** The issue lists four reasons. A
   host name that does not resolve is none of them. `port closed` would
   send the operator to the wrong fix.
7. **A sixth reason, `key refused`, and an optional `model_key`.** A model
   server started with an API key (vLLM `--api-key`) answers `401` on
   `/v1/models`. Without this, the check said `not an OpenAI endpoint` at
   each round and the agent waited for ever (review of #362). The key is
   read from `~/.coor/credentials` (mode 0600, the Prime Directive store)
   and goes as a bearer token to the model endpoint only, never to the
   broker. `401` or `403` gives `key refused`. Dropped: treat `401` as up
   (the check then cannot see if the model is served), and a key in
   `config.toml` (that file is not a secret store).
8. **Tally.** A table of counts for each model id, class, role and event.
   The broker counts `task` itself at each new lease (`201` of a take or of
   `next`; a renewal is not a task), with the lease kind as the role. The
   broker cannot see PRs, findings, rework rounds or contradicted reviews,
   so the agent records them with `coor model record <event> --role
   <role>`. The model comes from the stored record of the caller, never
   from a field. At most 1024 rows for each channel.
9. **Feature `models`.** An older broker refuses the `model` field with
   `400`. The CLI prints one line and sends the result again without it, so
   a client that is updated before the broker keeps its agents running.

## Dropped

- **A broker-side endpoint probe.** It cannot reach a private network, and
  it would make the broker an outbound scanner of addresses that a client
  names.
- **A separate registration route.** Two records of the same fact could
  disagree. The preflight report already runs each round.
- **A new status state for "endpoint down".** The preflight result already
  is the capacity level; a second state would show the same fact twice.
- **Routing by the tally.** The issue says that the owner chooses the model
  for each role. coor only counts.
- **Tallying from GitHub.** PRs, findings and rework rounds would need
  GitHub reads in the broker. The agent knows them and reports them.
- **Queue grants in the `task` count.** Only issue leases (take and
  `next`) count by themselves. A review slot or a merge lease is not a new
  task of the model; the agent records its review as `finding` or `pr`.
