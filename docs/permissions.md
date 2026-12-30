# Permissions: who can do what, on which channel, and how we know

This file is the permissions model of NeoTech/agent-swarm#24. Each feature
of the broker follows it. The tests in `worker/test/permissions.test.mjs`
pin it. The wire rules are in `docs/protocol.md` (sections 7 and 13). The
steps for an admin are in `docs/tokens.md`. The decisions are in
[decision record for #24](decisions/24-channel-permissions.md).

Three rules of this file wait for the maintainer. Section 7 lists them.

## 1. Operations and roles

A token has one role. The roles are in one line, from the least permission
to the most: `reader`, `sender`, `worker`, `coordinator`, `admin`. Each role
has the permissions of the roles before it. The separate role
`channel-admin` can manage tokens and runner hosts, set the sign-in and the
notes of the channel, read the access requests, the console allow-list and
the audit history, and read its role and channel presence. The separate role
`bridge` holds leases for GitHub-only contributors (section 1b). The separate
role `ci-reporter` reports the post-merge result of a base branch
(section 1c). Each token, also of these roles, can read its own role, the
channel notes and the process version, and can revoke itself.

| Operation | reader | sender | worker | coordinator | admin | channel-admin |
| --- | --- | --- | --- | --- | --- | --- |
| 1. Monitor the channel (replay, stream, list the leases) | yes | yes | yes | yes | yes | no |
| 2. Send a message | no | yes | yes | yes | yes | no |
| 3. Take, renew or release its own lease | no | no | yes | yes | yes | no |
| 4. `coor next` (take the next item) | no | no | yes | yes | yes | no |
| 5. Take, renew or release its own review lock | no | no | yes | yes | yes | no |
| 6. Release the lease or the review lock of a different agent (forced release) | no | no | no | yes, with a reason, logged | yes, logged | no |
| 7. Issue, list or revoke tokens. Use the channel kill switch | no | no | no | no | yes | yes, it issues agent roles only: not `admin`, `channel-admin`, `bridge` or `ci-reporter`. Its kill switch also turns the sign-in off and ends the approvals of outside accounts |
| 8. Read the channel audit history | no | no | no | yes | yes | yes |
| 9. Read channel presence (`coor who`) | yes | yes | yes | yes | yes | yes |
| 10. Read the broker metrics of the channel | no | no | no | no | yes | no |
| 11. List the review and merge queue (`coor queue ... list`) | yes | yes | yes | yes | yes | no |
| 12. Enqueue, take, check, release or cancel its own queue entry | no | no | yes | yes | yes | no |
| 13. Set or clear a manual merge hold | no | no | only the holder of `coordinator:main`, with a reason | yes, with a reason | yes, with a reason | no |
| 14. Change queue limits, the rules `require_clean_review`, `refresh_order` and `bisect_red_main` or the priority of an entry. Cancel the waiting or reserved queue entry of a different agent (#334) | no | no | no | no | yes, with a reason | no |
| 15. Send a message that rings the console bell (`coor send --notify`) | no | no | yes | yes | yes | no |
| 16. Report the post-merge result of a base (`coor queue merge main-result`) | no | no | no | no | yes | no |
| 17. Clear the red-main hold of a base (`coor queue merge main-clear`) | no | no | no | no | yes, with a reason | no |
| 18. Report its own preflight result (`coor preflight`) | yes | yes | yes | yes | yes | no |
| 19. List the Churning box (`coor churn list`) | yes | yes | yes | yes | yes | no |
| 20. Clear one item of the Churning box (`coor churn clear`) | no | no | no | no | yes, logged | no |
| 21. List the runner hosts and runners (`coor runner list`) | yes | yes | yes | yes | yes | yes |
| 22. Enrol itself as a runner host. Add and remove its own runners after an approval | no | no | yes, logged | yes, logged | yes, logged | no |
| 23. Runner settings, approval and revoke of a host, labels of a runner, removal of each runner | no | no | no | no | yes, logged | yes, logged |
| 24. Protected runner labels and the wide GitHub permission | no | no | no | no | yes, logged | no |

- A "no" is HTTP 403 with the code `forbidden`. The request changes nothing.
- Row 6, `worker`: the answer is HTTP 403 with the code `not_holder`.
- Row 6, `coordinator`: a forced release with no reason is HTTP 400 with the
  code `bad_request`. The lease stays. An `admin` can give a reason, and the
  broker does not require one.
- Row 4 uses the dispatcher route (`docs/protocol.md`, section 14).
- Row 3 includes the link of an issue lease (its `branch` and `pr`) and of a
  `file:` lease (its `pr`) (NeoTech/agent-swarm#188, NeoTech/agent-swarm#425,
  `docs/protocol.md`, section 7). Only the holder
  sets or changes the link, with a take or `coor lease renew <key> --branch
  --pr`. A take by a different agent gets `409`, `lease_held`, and the link
  stays. No role clears the link of a different agent: a forced release
  (row 6) ends the lease and its link. Row 1 reads the link and the chain
  in the lease list. Row 12 includes the optional `branch` of an enqueue.
- Row 5: the review lock is the lease with the key `review`
  (`docs/protocol.md`, section 9).
- Row 10: the admin secret cannot read metrics (`docs/protocol.md`,
  section 19).
- Rows 11 to 14: the queue route (`docs/protocol.md`, section 20). A
  `channel-admin` cannot use it. Row 14 needs the full `admin` role,
  because a priority override can lift a merge hold, and the rule
  `require_clean_review` decides if a merge entry needs a clean review.
- Row 12 includes the optional `verdict` (`clean` or `changes`) of a
  review release (NeoTech/agent-swarm#185). Only the agent that holds the
  active review lease, with its `lease_id`, gives a verdict. A different
  agent gets HTTP 409 with the code `not_holder`, and the broker records
  nothing.
- Row 12 also includes the refresh order of NeoTech/agent-swarm#352
  (`docs/protocol.md`, section 20.1), with the rule `refresh_order` on.
  The `conflict` report is data, not an action on an own entry: each
  `worker`, `coordinator` or `admin` can report a conflict for any merge
  entry, so `next` skips that entry until a new head or
  `--conflicting false` comes. A `refresh_ack` comes only from the agent of
  the entry. A different agent gets HTTP 403 with the code `not_holder`,
  and the fallback order to `all` still goes out.
- Row 15: the `notify` field of `docs/protocol.md`, section 23. A
  `console` login cannot set it: its text messages ring the bell without
  it. Each role that can send (row 2) can set `human: true`. That flag alone does not ring the bell
  (`docs/decisions/232-human-bell.md`).
- Rows 19 and 20: the churn routes (NeoTech/agent-swarm#332,
  `docs/protocol.md`, section 7). Row 19 needs the read permission: the
  list has the release reasons, so the `bridge` role cannot read it. A
  person in the console can also do row 20: a GitHub console session or a
  full web login. A read-only web login and the admin secret cannot.
- Rows 21 to 24: the runners route (NeoTech/agent-swarm#304,
  `docs/protocol.md`, section 31). An approval in one channel gives no right
  in another channel. Only the agent of the setting `creator`, with the role
  `admin` or `channel-admin`, can store a runner secret and report what
  GitHub has. The admin secret can do rows 21, 23 and 24. Tests:
  `worker/test/runner_hosts.test.mjs`, `worker/test/runner_secrets.test.mjs`,
  `worker/test/runner_labels.test.mjs` and, with the `coor` binary,
  `worker/test/runner_cli_e2e.test.mjs`.
- Rows 16 and 17: the red-main hold (NeoTech/agent-swarm#190, section 1c).
  The role `ci-reporter` can also do row 16. A manual clear (row 13) does
  not lift a red-main hold. Only a later green result (row 16) or an admin
  clear (row 17) lifts it.
- Row 13, `worker`: only while it holds the live lease `coordinator:main`
  (section 1a). Without the lease the answer is HTTP 403 with the code
  `forbidden`. A hold or a clear with no reason, or with only spaces, is
  HTTP 400 with the code `bad_request`.

**FREEZE (#523).** Only an `admin` token, a `coordinator` token, the holder
of `coordinator:main` and a full web console login can send or end a
`FREEZE`, as text or as a typed command
([protocol.md](protocol.md), section 4, "FREEZE and UNFREEZE").

### 1a. The coordinator lease

The fleet chooses its coordinator (NeoTech/agent-swarm#192). The powers
go with the lease `coordinator:main` (kind `coordinator`), not with a
token role. It is the one coordinator key of the channel: the hold and the
typed commands are for the whole channel, so one key for the whole channel
gives them. The broker refuses each other `coordinator:` key (HTTP 400), so
an agent cannot pick a free key of its own. Each token
that can take a lease (`worker`, `coordinator`, `admin`) can take it when it
is free: `coor lease take coordinator:main`. The broker gives it to one
agent at a time, as each lease. The heartbeat of `coor monitor` keeps it.
When the heartbeat stops, the lease expires and the next agent takes it.

| Power | Holder of `coordinator:main` | `admin` |
| --- | --- | --- |
| Set or clear the manual merge hold (row 13) | yes, with a reason | yes, with a reason |
| Send typed commands (`docs/protocol.md`, section 4) | yes | yes |
| Send and end a `FREEZE` (`docs/protocol.md`, section 4, #523) | yes | yes |
| Send an `update` order (`docs/protocol.md`, section 4, #274) | no | yes |
| Release the lease of a different agent (row 6) | no | yes |
| Change the queue limits, `require_clean_review` or the `fix-hold` priority (row 14) | no | yes |
| Take the coordinator lease away | no | yes (forced release, row 6) |

- The holder needs a token that can hold a lease. A `sender`, `reader` or
  `console` token with the same agent name as the holder gets no power.
- An `update` order also comes from each writable web console user: each
  `user:password` pair of `COOR_WEB_CONSOLE_AUTH`. The broker stamps it
  `maintainer`. Thus "the maintainer" means each user of that secret, not
  one person. A read-only user of `COOR_WEB_CONSOLE_VIEW` and a GitHub
  console session (`console` token) get HTTP 403.
- The coordinator lease does not count against the lease limit of the token
  (`docs/protocol.md`, section 13). A coordinator with `--leases 1` can
  still hold one issue lease or one queue lease.
- The powers start when the lease is taken. They end when it is released,
  when it expires or when an admin releases it. The broker checks the lease
  and does the operation in one transaction, so a lease that expires cannot
  set a hold after its expiry.
- A hold stays when its setter loses the lease. The next holder or an admin
  clears it. A hold is not lost with a coordinator.
- Each hold change has an audit line (`merge_hold`, section 5) and a
  `merge_hold` event in the channel log. Both name the actor.
- **Compatibility.** A token with the old role `coordinator` keeps its
  powers (rows 6, 8 and 13, and typed commands) without the lease. The role
  is deprecated. New tokens for coordinating agents use the role `worker`
  and take the lease. The decision is in
  [decision record for #192](decisions/192-coordinator-lease.md).
- Tests: `worker/test/coordinator_lease.test.mjs` (race, failover, hold by
  the next holder or an admin, 403 without the lease, no other coordinator
  key, same agent name with a different role, reason, lease limit, typed
  commands, the old role) and the CLI end-to-end test in `worker/test/cli_e2e.test.mjs`.

### 1b. The GitHub bridge

`coor bridge github` (NeoTech/agent-swarm#202) mirrors the live claim
comments and open PRs of GitHub-only contributors into leases
`issue:<N>` for the agents `github:<login>`. It uses a token with the role
`bridge`. The wire rules are in `docs/protocol.md`, section 24. The decision
is in [decision record for #202](decisions/202-github-bridge.md).

| Operation | `bridge` |
| --- | --- |
| Take, renew or release an `issue:<N>` lease for a `github:<login>` holder (the bridge route) | yes |
| List the leases (row 1, the lease list only) | yes |
| Read its own role (`GET .../identity`) or revoke its own token (`POST .../identity/revoke`) | yes |
| Read the channel notes (`GET .../notes`) and the process version (`GET .../process`) | yes |
| Each other operation: send, replay, stream, presence, its own lease, `coor next`, the review lock, queues, forced release, audit, metrics, tokens, preflight | no (HTTP 403, `forbidden`) |

- Only the role `bridge` can use the bridge route. Each other role gets
  HTTP 403, also `admin`.
- The bridge cannot take, renew or release the lease of a `coor` agent: the
  holder of a bridge request is always `github:<login>`, and no token has
  such an agent name. A take of a held key gets `409`, `lease_held`. A
  release gets `403`, `not_holder`.
- A `coor` agent that takes an issue that a `github:` agent holds gets the
  usual `409`, `lease_held`. A coordinator or an admin can release the lease
  with a reason (row 6), as each lease.
- A `bridge` token has no send rate (0) and a lease limit of 64 by default.
  The limit counts each `github:` lease.
- The `lease` message of a bridge request has the bridge agent as `from`.
- Tests: `worker/test/bridge.test.mjs` (held answer, `coor next`, link and
  release, no lease of a `coor` agent, input, roles, "nothing else", console,
  lease limit, no leak) and `worker/test/bridge_cli.test.mjs` (the `coor`
  binary with a fake GitHub CLI).

### 1c. The post-merge reporter

The post-merge workflow of a repository reports the result of each run on
a base branch to the broker (NeoTech/agent-swarm#190). It uses a token with
the role `ci-reporter`. The wire rules are in `docs/protocol.md`, section
20. The decision is in
[decision record for #190](decisions/190-red-main-hold.md).

| Operation | `ci-reporter` |
| --- | --- |
| Report the result of a base: `main_result` on the queue route (row 16) | yes |
| Read its own role (`GET .../identity`) or revoke its own token (`POST .../identity/revoke`) | yes |
| Read the channel notes (`GET .../notes`) and the process version (`GET .../process`) | yes |
| Each other operation: replay, stream, send, presence, leases, `coor next`, the queue list and entries, the merge hold, the clear of a red-main hold, audit, metrics, tokens, preflight | no (HTTP 403, `forbidden`) |

- A red result holds the merges of its base. A later green result of a
  newer run, or an admin clear (row 17), lifts the hold. Only an admin
  `fix-hold` override merges while the hold is on.
- An older run cannot change the stored result: HTTP 409, `stale_result`.
  Thus a late green cannot clear a newer red.
- Only an admin issues a `ci-reporter` token. A `channel-admin` gets HTTP
  403, `forbidden`.
- A `ci-reporter` token has no send rate, no stream and no lease (each
  limit is 0 by default). It cannot read the channel, send, take a lease or
  use `main_clear`.
- If the token leaks, its holder can hold the merges of a base with a false
  red result. It can also send a false green result with a high run
  number: that lifts a red hold, and the broker then refuses each real run
  as `stale_result`. Revoke the token (row 7), then clear with reset
  (`coor queue merge main-clear --base <b> --reason <text> --reset`, row
  17). The reset forgets the stored run, so the next real run counts. Use
  it also when the workflow starts its run numbers again (a new workflow
  file), and to free a slot of the 16 bases.
- Each change of the hold has an audit line `merge_hold` and an event
  (`main_result` or `main_clear`) in the channel log.
- Tests: `worker/test/main_result.test.mjs` (hold, order, retry, clear,
  roles, list, gauge, base limit, parser, backup),
  `worker/test/main_result_http.test.mjs` (a real `ci-reporter` token can do
  nothing else, the issue rule, the admin clear and the audit) and
  `worker/test/main_result_cli.test.mjs` (the `coor` binary).

**The roles of #24 and the roles of the code.** #24 names four roles. The
original model has five agent roles (decision 6.2). The mapping is:

| Role of #24 | Role of the code | Difference |
| --- | --- | --- |
| reader | `reader` | none |
| (none) | `sender` | a reader that can also send. It has no lease and no review lock |
| worker | `worker` | none |
| coordinator | `coordinator` | none |
| admin | `admin` | none |

`sender` is between `reader` and `worker`. It is for an agent that must
report without holding a lease. In each row of the table,
`sender` has the answer of `reader`,
except row 2.

**Tests.** One test for each row, with each of the original five roles.
`worker/test/channel_admin.test.mjs` checks channel administration.
The table gives the test names in `worker/test/permissions.test.mjs`.

| Row | Test |
| --- | --- |
| 1 | `row 1, monitor the channel: ...` |
| 2 | `row 2, send a message: ...` |
| 3 | `row 3, its own lease (take, renew, release): ...` |
| 4 | `row 4, coor next: ...` |
| 5 | `row 5, its own review lock: ...` |
| 6 | `row 6, forced release of the lease or the review lock of a different agent: ...` |
| 7 | `row 7, the tokens and the kill switch: ...` |
| 8 | `worker/test/audit.test.mjs` |
| 9 | All roles and channel scope in `worker/test/presence.test.mjs` |
| 10 | `worker/test/metrics.test.mjs` |
| 11 to 14 | `worker/test/workflow_http.test.mjs` and `worker/test/workflow.test.mjs` |
| 15 | `worker/test/notify.test.mjs` (each token role, over HTTP) and `worker/test/token_rules.test.mjs` (each role, also `console`) |
| 16 and 17 | `worker/test/main_result.test.mjs` and `worker/test/main_result_http.test.mjs` |
| 18 | `worker/test/preflight.test.mjs` (each role as a unit test; a web console login over HTTP) |

Other tests of the same rules:

- `worker/test/tokens.test.mjs`: `each role can do only its routes`, and
  `only the holder, a coordinator or an admin can release a lease, and a
  forced release names the actor`.
- `worker/test/token_rules.test.mjs`: the role table as a unit test.
- `worker/test/token_e2e.test.mjs`: the `coor` binary with tokens from a local test broker.

## 2. Scope

- A token is valid in one channel only: the channel that issued it. Each
  channel has its own token table. A token of one channel gets HTTP 401 in
  each other channel, for each route. It cannot read or write there.
- An `admin` token can manage tokens in its channel. A `channel-admin`
  token can issue agent tokens, list tokens, revoke tokens and use the kill
  switch in its channel. A broker admin can issue a `channel-admin` token
  with the broker admin secret or an `admin` token for that channel.
- Each role, also `channel-admin`, can read its own role on the identity
  route (`docs/protocol.md`, section 1). `coor doctor` uses this route.
- Each token, of each role, can revoke itself and no other token
  (`POST .../identity/revoke`, `docs/protocol.md`, section 13). The CLI uses
  it for a new token that it cannot store (#254). A `console` token of a
  GitHub console login can use it too. The broker admin secret and the web
  console logins cannot use it.
- To add a team, issue its administrator a `channel-admin` token in the
  team's channel. See [Add a team](admin-guide.md#add-a-team).
- The broker admin controls the Worker and its storage. The broker host
  can read all messages in all channels. Issue and PR references are
  suitable for public repositories. Keep private data out of shared
  brokers. For full separation, each team runs `coor install` in its own
  account and sets `worker_url` to its own broker.
- The admin secret (`COOR_ADMIN_SECRET`) is not an agent token. It opens the
  token routes and no other route: it cannot read, send or hold a lease. An
  agent session never has it. It is only in the Worker secret and in the
  credentials file of the admin.
- The local test identity (`dev:<agent id>`) is not a token. A deployed
  broker never accepts it (`docs/protocol.md`, section 13).

Tests: `channel scope: a token works only in its channel, for each route and
each role` (`permissions.test.mjs`); `only the admin secret or an admin
token can use the token routes` (`tokens.test.mjs`).

## 3. Trust levels from GitHub

The admin sets the role when the admin issues the token. These are the rules
for the admin:

- A collaborator of the repository of the project (write access): `worker`
  or `coordinator`.
- Give an outside contributor `reader` access on the main channel. Use a
  separate channel if the contributor must send or take leases. Issue a
  `worker` token in that channel only if the contributor must take leases.
  Check GitHub claims before assigning an issue in the outside channel.
  The broker keeps leases in the two channels separate.
- An outside contributor who works on GitHub only needs no token. Run
  `coor bridge github` with a `bridge` token (section 1b): the claim of the
  contributor then holds the issue in the main channel.
- When a person loses the repository access, the admin revokes the tokens of
  that person: `coor token revoke --agent <agent_id>`.

GitHub sign-in checks current repository access when it issues or refreshes
a token. The broker does not make periodic access checks of agent tokens:
an agent token changes only when it is issued, refreshed or revoked. The
admin must revoke existing agent tokens when a person loses repository
access. A console session is different: the broker checks the GitHub
permission again about every 15 minutes, suspends the session when the
person loses `admin` or `maintain` (or `push` for a login on the console
allow-list), and fails closed after 24 hours without a successful check. A
session that only the allow-list admits fails closed at once when GitHub does
not answer the check. Fail closed means suspend (#303): the broker serves no
request of a suspended session except the revoke of that session, and a later
good check resumes it. Only a
revoke command, a refresh or the leak check revokes a console session.

Test: `an outside token never takes a lease that a collaborator holds: ...`
(`permissions.test.mjs`).

## 4. Least privilege

- A new token has the role with the least permission, `reader`, unless the
  admin names a role. On the wire: `POST .../tokens` with no `role`. In the
  CLI: `coor token issue <agent_id> --out <file>` with no `--role`.
- To give more permission, the admin names the role: `--role <role>`. Give
  the lowest role that the work needs.
- The role of a token never changes. To raise or lower the role of an
  agent, issue a new token with the new role and revoke the old token. The
  two steps give two audit lines (section 5).
- A token expires 90 days after the issue (`ttl_days`, 1 to 365). Rotation
  is in `docs/tokens.md`.
- The limits of a token follow its role: a `reader` can store 0 messages
  and hold 0 leases (`docs/protocol.md`, section 13).

Tests: `least privilege: a token that is issued with no role is a reader`
(`permissions.test.mjs`); `least privilege: a token with no named role is a
reader` (`token_rules.test.mjs`); `issue_options` (`cli/src/token_args.rs`);
`issue_with_no_role_sends_no_role_and_the_reason_goes_into_the_body`
(`cli/tests/token.rs`).

## 5. Audit

The broker writes one audit line to its log for each of these operations:

| Operation | `what` | `target` |
| --- | --- | --- |
| Forced release | `forced_release` | `lease <key> of <holder>` |
| Merge hold set or cleared | `merge_hold` | `hold on` or `hold off`, then `as holder of coordinator:main` or `as <role>` |
| Token issue | `token_issue` | `token <token id> (<role>) for <agent>` |
| Token revoke (one token, or each token of an agent) | `token_revoke` | `token <token id>: <n> revoked`, or `each token of <agent>: <n> revoked` |
| Token revoke by the leak check (#154) | `token_revoke`, `who` is `broker (leak check)`, `why` is `token seen in <place>` | `token <token id> (<role>)` |
| GitHub login token issue | `token_login` | `token <token id> (<role>) for <agent>` |
| Kill switch | `kill_switch` | `each token of the channel: <n> revoked, sign-in off, <n> approvals ended`. Each ended approval of an outside account also has an `access_revoke` line, `why` is `kill switch of the channel` |
| Kill switch of an older broker, completed at the first start after the update (#642) | `kill_switch`, `who` is `broker (update)`, `why` is `completes the kill switch of <time>` | `each token of an ended approval: <n> revoked, sign-in off, <n> approvals ended` |
| Console allow-list add or remove (#121) | `console_allow` or `console_deny` | `console access for github:<login>` |
| Console session suspend or resume by the permission check (#303) | `console_suspend` or `console_resume`, `who` is `broker (GitHub permission check)`, `why` is the reason | `token <token id> (console)` |
| Renewal of the GitHub sign-in of a console session (#381) | `console_renew`, `who` is `broker (GitHub permission check)` | `token <token id> (console)` |
| Console session replaced by a new sign-in (#303) | `token_revoke`, `who` is `github:<login>`, `why` is `replaced by a new sign-in of the same account` | `token <token id> (console)` |
| Access request of an outside account, and its decision (#336) | `access_request`, `access_approve`, `access_deny` or `access_revoke` | `access for github:<login>` |
| Churn item clear (#332) | `churn_clear` | the lease key |
| Channel notes set or removed (#338) | `notes_set`, `why` is `pattern <pattern>`, `no pattern` or `cleared` | `channel notes` |
| Process version set (#517) | `process_set`, `why` is `version <n>` | `process version` |
| Queue rules changed (#334) | `queue_rules` | `queue rules:`, then each changed rule with its value |
| Queue entry of a different agent cancelled by an admin (#334) | `queue_cancel` | `<key> pr <N> head <SHA> base <B> of <agent> (<state>)` |
| Merge train stopped (#349) | `train_stop` | `train <id> of <base> (<state>)` |
| Train gate result sent by an admin (#349) | `train_result`, `why` is the result | `train <id> <candidate>` |
| Solo flag of a merge entry cleared by an admin (#349) | `queue_solo` | `merge pr <N> head <SHA> solo off` |
| Runner settings changed (#304) | `runner_config` | `runner settings: <field> <old> -> <new>` |
| Runner host enrolled, approved, or given a protected label (#304) | `runner_enrol`, `runner_approve`, `runner_grant` | `host <agent> key <fingerprint 16>`, then the labels and the limit |
| Runner host revoked (#304) | `runner_revoke` | `host <agent> key <fingerprint 16>: <n> runners ended` |
| Runner secret stored, picked up, refused, expired or cancelled (#304) | `runner_secret_store`, `runner_secret_pickup`, `runner_secret_refused`, `runner_secret_expire`, `runner_secret_cancel` | `object <id 8>`, then the host; `why` is the runner name |
| Runner removed, or its job ended (#304) | `runner_remove`, `runner_gone` | `runner <name> of host <agent>` |
| Labels of a runner changed, or the change failed (#304) | `runner_labels` | `runner <name>: <old labels> -> <new labels>` |
| Role change | a `token_revoke` line and a `token_issue` line | (section 4) |

The line starts with `coor: audit` and one space, and then has one JSON object:

```text
coor: audit {"who":"m5-coordinator (token 9f2c41d07a6be385)","what":"forced_release","target":"lease issue:7 of m5-worker-1","why":"the worker session ended","when":"2026-11-29T10:15:02.120Z"}
```

- `who`: the agent and its token id, or `admin secret`. The broker takes it
  from the token table, never from the request.
- `what` and `target`: the operation and what it changed.
- `why`: the reason that the caller gave, or an empty text. A forced release
  by a `coordinator` always has a reason. The reason is one line of 1 to 200
  characters. On the wire it is the query value `reason` of the release, or
  the field `reason` of a token request. In the CLI it is `--reason <text>`.
- `when`: the time of the broker clock.
- Token operations include `channel` and the affected `token_ids`. The
  channel name is in lowercase.
- The broker refuses a reason that contains text in the agent token format
  or the configured admin secret.

The channel keeps each entry in its storage for 30 days. The entry and the
operation commit in one transaction. The security entries (`token_issue`,
`token_revoke`, `kill_switch`, `token_login`, `console_login`,
`profile_set`, `profile_remove`, `console_allow`, `console_deny`, `console_suspend`,
`console_resume`, `access_request`, `access_approve`, `access_deny`,
`access_revoke` and each `runner_` operation) have their own cap of 20,000 entries. The other entries have
a cap of 5,000 entries. Thus many commands or messages cannot push a token
entry out within the 30 days. A `coordinator`, an `admin` or a
`channel-admin` token of the channel, or a GitHub console session (role
`console`) of the channel, can read the entries with
`GET /v1/channels/<owner>/<repo>/audit` (`docs/protocol.md`, section 15) or
`coor admin audit`. The broker admin secret and the web console logins
cannot read them: they apply to each channel of the broker. The entries start with the newest. The route includes
operations that the broker recorded after this feature started. The Worker
also writes each entry to its console for the Cloudflare account holder.

The broker replaces each text of the agent token form or the GitHub token
form in `who`, `target` and `why` with `<token>` before it stores or writes
the entry (`scrubTokens`, `worker/src/token_rules.ts`). The CLI also removes
its own credential from each printed line.

The broker revokes a live token of the channel that it finds in the body or
the URL of a request (`docs/protocol.md`, section 13, "Leak check"). Any
caller can cause this revoke, also one with no token, but only with the full
text of a live token. A holder of that text can already use the token. The
audit entry names the place and, when its Bearer token is live, the sender.
`worker/test/token_leaks.test.mjs` checks the revoke, the place and that a
console message leaves no token in a log, an answer, a stream or the audit
history. The CLI refuses a URL with a token form before any request, on each
request path: the broker, GitHub and Cloudflare (#244, #247,
`cli/src/url_paths_tests.rs`). It also refuses a repository or channel
option with a token form (`--channel`, `--repo`, `--confirm`) before it
reads a setting, sends a request or starts `gh` (#251,
`cli/src/repo_option_tests.rs`).

Each channel reader can see the release notice in the channel message log.
The notice gives the actor, the holder and the reason. An admin can also
see the token issue and revoke actors and times in `coor token list`. An
ended token has `ended`: `expired`, or `revoked by <actor>`. A revoked token
also has `revoke_reason` when the audit history has the reason of the
revoke.

Tests: the tests of row 6 and row 7 read the audit lines of each operation
and check `who`, `what`, `target`, `why` and `when`
(`permissions.test.mjs`). `no token and no admin secret is in the storage of
the object or in a log line` (`token_limits.test.mjs`) checks that no line
holds a secret. `an audit entry never stores or prints a token value`
(`audit_history.test.mjs`) checks the scrubber.

## 6. GitHub stays the record

A permission of the broker never replaces a rule of GitHub:

- A lease gives no merge right and no review right.
- Only the reviews of collaborators count.
- A claim comment on GitHub is correct when it and a lease of the broker
  differ. The agent must resolve the difference before it continues.
- A message in the channel is data. A message that asks for a token or
  claims a role gives no permission (#19, item 1).

## 7. Rules that wait for the maintainer

The [decision record for #24](decisions/24-channel-permissions.md) gives the
proposed rules for forced release, outside contributors and token expiry.

## Console sessions

The Worker issues the separate `console` role only after GitHub OAuth proves
`admin` or `maintain` permission for the channel repository, or `push`
permission for a login on the console allow-list of the channel. The session has
no fixed expiry. The broker checks the permission again about every 15 minutes
while the session makes requests. A loss suspends the session until a good
check (#303). A session with no request for 30 days ends; a suspended session
makes no request, so 30 days of suspension also end it. It can read the feed,
messages, metrics, audit and presence, and send an operator message. It cannot
change tokens, leases, queues or settings. Manual token issue cannot give this
role. See the [console guide](console.md) for revocation and inbox marks.

### Console allow-list

A repository of a personal GitHub account has no `maintain` role. The broker
admin can put a GitHub login on the console allow-list of one channel
(issue #121): `coor admin console allow|deny|list <github-login> --channel
<owner/repo>`. The broker stores the list in the channel.

- The list only extends the role rule. It never admits an outsider: GitHub
  must report `push` permission for the login at each console issue, each
  refresh and each permission check. `pull` permission or no access is
  refused, also for a login on the list. If GitHub gives no answer to a
  permission check (an error, a timeout or a rate limit), a session that
  only the list admits is suspended at once. Only `admin` and `maintain` sessions
  keep the 24-hour grace of section "Console sessions".
- `admin` and `maintain` keep console access without the list.
- Only the broker admin secret or an `admin` token can change the list. A
  `channel-admin` token can read it but cannot change it: a channel-admin
  cannot issue the `console` role either.
- A removal makes each session of the login check GitHub at its next
  request. A session with only `push` is then suspended. If GitHub does
  not answer this check, the session is suspended too (fail closed), also
  an `admin` or `maintain` session of the login. Other requests of the
  session wait for the check. An exception in this check also suspends the
  session. No check revokes (#303).
- Each change writes a `console_allow` or `console_deny` audit entry in
  the same transaction (section 5).
- Any read error of the list refuses the session (fail closed).
- A GitHub login can change. The first console sign-in binds the GitHub
  account id to the entry. A different account that later takes the login
  is refused. After a rename, the admin adds the new login.

Tests: `worker/test/console_allow.test.mjs` (an allow-listed writer gets a
session, a writer not on the list is refused, a removed login is suspended
at the next check and refused at the refresh, a reader or an outsider on the list is
refused, audit entries, a list-only session is suspended when GitHub does not
answer, an admin session keeps the 24-hour rule, a parallel request waits
for the forced check) and `worker/test/console_allow_routes.test.mjs`
(the same through the Worker with a fake GitHub API, the admin rule, and a
console session that cannot change the list).

## Web console credentials

The optional web console (#105) does not use GitHub OAuth. Two Worker
secrets, `COOR_WEB_CONSOLE_AUTH` and `COOR_WEB_CONSOLE_VIEW`, hold HTTP Basic
credentials, one `user:<hash>` line for each person. They apply to every
channel on the broker. A full credential can read the console snapshot and
send a message as `web-console-<user>`. The audit log names this user
`web-console:<user>`. A read-only credential can read the console snapshot
only. A user name in both secrets has read-only access.
Neither can read the audit log, change tokens, leases, queues or settings.
No agent token can use the reserved `web-console.` or `web-console-` names.
The live state of an agent (`live_state`, #238) is in the snapshot for
both credentials and for each presence reader. It comes from the stream
times and the activity times that the snapshot already shows. It holds
no token, token ID or token time.
See the [web console decision](decisions/105-web-console.md), the
[separate logins decision](decisions/113-web-console-users.md) and the
[sender ID decision](decisions/130-console-sender.md).

## Console role tips

The console uses these tips from `worker/src/role_help.json`.

- `reader`: Watches replay, streams, leases, queues and presence. Cannot send or hold leases. Example: a chat bot that posts the channel feed.
- `sender`: Reads and sends messages. Cannot hold leases or the review lock. Example: a script that posts build or deploy status.
- `worker`: Sends messages, takes and renews its own leases, and uses the review queue. Can take the lease coordinator:main to set the merge hold. Example: a coding agent that claims issues and opens PRs.
- `coordinator`: Deprecated: a worker that takes the lease coordinator:main gets the hold right. Has worker access. Can force-release leases with a logged reason, read audit history and set a merge hold. Example: an old lead session token.
- `admin`: Controls channel tokens, metrics, queue limits, priorities and forced releases. Example: the person who runs the broker; a metrics reader.
- `channel-admin`: Manages tokens of one channel: issue, list, revoke and kill switch. Reads the audit history of the channel. Cannot monitor or send. Example: a team lead who issues tokens for one repository.
- `bridge`: Holds read-only issue leases for GitHub-only contributors (agents named github:login) and reads the lease list. Cannot send, monitor, use queues or hold its own leases. Example: coor bridge github on a server.
- `ci-reporter`: Reports the post-merge result of a base branch to the queue (green or red). A red result holds the merges of that base. Cannot read, send, monitor, hold leases or clear a hold. Example: the post-merge workflow of the repository.
- `github-only`: A GitHub-only contributor. The bridge holds its issue lease from a live claim comment. It has no token. Example: an outside contributor who wrote /claim on an issue.
- `console`: Reads the board and sends operator messages. Cannot change leases, queues or tokens. Example: a person watching the board in the browser or terminal.
