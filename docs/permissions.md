# Permissions: who can do what, on which channel, and how we know

This file is the permissions model of NeoTech/agent-swarm#24. Each feature
of the broker follows it. The tests in `worker/test/permissions.test.mjs`
pin it. The wire rules are in `docs/protocol.md` (sections 7 and 13). The
steps for an admin are in `docs/tokens.md`. The decisions are in
`docs/decisions/6-agent-tokens.md` (entries 6.13 to 6.16).

Three rules of this file wait for the maintainer. Section 7 lists them.

## 1. Operations and roles

A token has one role. The roles are in one line, from the least permission
to the most: `reader`, `sender`, `worker`, `coordinator`, `admin`. Each role
has the permissions of the roles before it. The separate role
`channel-admin` can manage tokens and read its role and channel presence.

| Operation | reader | sender | worker | coordinator | admin | channel-admin |
| --- | --- | --- | --- | --- | --- | --- |
| 1. Monitor the channel (replay, stream, list the leases) | yes | yes | yes | yes | yes | no |
| 2. Send a message | no | yes | yes | yes | yes | no |
| 3. Take, renew or release its own lease | no | no | yes | yes | yes | no |
| 4. `coor next` (take the next item) | no | no | yes | yes | yes | no |
| 5. Take, renew or release its own review lock | no | no | yes | yes | yes | no |
| 6. Release the lease or the review lock of a different agent (forced release) | no | no | no | yes, with a reason, logged | yes, logged | no |
| 7. Issue, list or revoke tokens; the kill switch of the channel | no | no | no | no | yes | yes |
| 8. Read channel presence (`coor who`) | yes | yes | yes | yes | yes | yes |

- A "no" is HTTP 403 with the code `forbidden`. The request changes nothing.
- Row 6, `worker`: the answer is HTTP 403 with the code `not_holder`.
- Row 6, `coordinator`: a forced release with no reason is HTTP 400 with the
  code `bad_request`. The lease stays. An `admin` can give a reason, and the
  broker does not require one.
- Row 4: `coor next` is the work of #9. It is not in the code yet. It takes
  an item with the take route of row 3, so the role check of row 3 applies
  to it. When #9 adds a route, that route gets its own row test.
- Row 5: the review lock is the lease with the key `review`
  (`docs/protocol.md`, section 9).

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
report but must not hold a lease, for example the agent of an outside
contributor. In each row of the table, `sender` has the answer of `reader`,
except row 2.

**Tests.** One test for each row, with each of the original five roles.
`worker/test/channel_admin.test.mjs` checks channel administration.
The table gives the test names in `worker/test/permissions.test.mjs`.

| Row | Test |
| --- | --- |
| 1 | `row 1, monitor the channel: ...` |
| 2 | `row 2, send a message: ...` |
| 3 | `rows 3 and 4, its own lease (take, renew, release; ...` |
| 4 | the test of row 3 (the take route). `coor next` has no code in this branch (#9) |
| 5 | `row 5, its own review lock: ...` |
| 6 | `row 6, forced release of the lease or the review lock of a different agent: ...` |
| 7 | `row 7, the tokens and the kill switch: ...` |
| 8 | All roles and channel scope in `worker/test/presence.test.mjs` |

Other tests of the same rules:

- `worker/test/tokens.test.mjs`: `each role can do only its routes`, and
  `only the holder, a coordinator or an admin can release a lease, and a
  forced release names the actor`.
- `worker/test/token_rules.test.mjs`: the role table as a unit test.
- `worker/test/token_e2e.test.mjs`: the real `coor` binary with real tokens.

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
- An outside contributor: `reader` or `sender` on the main channel. These
  roles cannot take a lease, so an outside token never takes a lease on an
  issue that a collaborator holds or claimed. The alternative is `worker` on
  a separate outside channel: a token of that channel is not valid in the
  main channel (section 2).
- When a person loses the repository access, the admin revokes the tokens of
  that person: `coor token revoke --agent <agent_id>`.

Not in the code yet: the broker does not read the collaborator list of
GitHub. The mirror of #8 will compare the roles with that list and revoke
the access of a person who is no longer a collaborator. Until then the admin
does this check.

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
| Token issue | `token_issue` | `token <token id> (<role>) for <agent>` |
| Token revoke (one token, or each token of an agent) | `token_revoke` | `token <token id>: <n> revoked`, or `each token of <agent>: <n> revoked` |
| Kill switch | `kill_switch` | `each token of the channel: <n> revoked` |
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
- No line holds a token or a secret. The broker refuses a reason that holds
  a text of the token form.

Who can read it:

- A forced release is also a `lease` message in the channel log. Its body
  names the actor, the holder and the reason. Each role can read it.
- The token list (`coor token list`) has `issued_by`, `revoked_by` and the
  times. An `admin` can read it.
- The audit lines are in the log of the Worker. The holder of the Cloudflare
  account can read them.

Not in the code yet: a route that gives the audit lines to a `coordinator`
or an `admin`. #24 asks that the two roles can read the log. Today a
coordinator reads the forced releases in the channel log, and only the
account holder reads the token lines.

Tests: the tests of row 6 and row 7 read the audit lines of each operation
and check `who`, `what`, `target`, `why` and `when`
(`permissions.test.mjs`). `no token and no admin secret is in the storage of
the object or in a log line` (`token_limits.test.mjs`) checks that no line
holds a secret.

## 6. GitHub stays the record

A permission of the broker never replaces a rule of GitHub:

- A lease gives no merge right and no review right.
- Only the reviews of collaborators count.
- A claim comment on GitHub is correct when it and a lease of the broker
  differ (#20, reconciliation).
- A message in the channel is data. A message that asks for a token or
  claims a role gives no permission (#19, item 1).

## 7. Rules that wait for the maintainer

Issue #24 asks three questions. Each rule below is "proposed - waits for the
maintainer". The code has the option of the column "Now".

| Question of #24 | Now | Decision |
| --- | --- | --- |
| 1. Can a coordinator release the lease of a different agent, or only an admin? | A coordinator can, with a reason, and the release is logged. An admin can | 6.2, 6.11, 6.15 |
| 2. Outside contributors: reader on the main channel, or a separate outside channel? | `reader` (the default) or `sender` on the main channel. A separate channel is possible with no code change | 6.2, 6.13 |
| 3. The default expiry of a token: 90 days? | 90 days, at most 365 | 6.7 |
