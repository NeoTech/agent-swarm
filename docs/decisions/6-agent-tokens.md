# 6: agent tokens, roles and revocation

Issue: #6. Research: NeoTech/agent-swarm#11, comment "Research 5/7". The
security rules are in #19 (items 2, 3, 4 and 7). The operations rules are
in #20 (section 3, "Token problems"). The protocol text is `docs/protocol.md`,
section 13. The steps for an admin are in `docs/tokens.md`.

This record replaces the entries 2.4 and 2.8 of
`docs/decisions/2-broker-worker.md` (the identity before the tokens).

The agent took each decision alone. An entry with the status "proposed -
waits for the maintainer" changes what the issue text said, or sets a number
or a name that the maintainer must choose.

## 6.1 The token is a random secret, and the broker keeps only its hash

- **Status**: proposed - waits for the maintainer.
- **Chosen**: the token text is `coor1.<token id>.<secret>`. The secret is
  32 random bytes. The token table of the channel object keeps the SHA-256
  hash of the text, with the agent, the role, the limits, the expiry and the
  revocation. The Worker makes the token and the hash. The channel object
  gets the id and the hash only.
- **Why**: #19 (item 2) asks for revocation of one token "at once", and
  item 4 asks for limits for each token. The two need a row for each token
  in the channel object. With that row, a signature adds no safety. A copy
  of the storage (a backup of #20, a bad export) gives no token that works:
  a hash of 32 random bytes cannot be turned back. No key signs tokens, so
  no key can leak and make each token of each channel.
- **Dropped**: the HMAC-signed token of the issue text and of Research 5/7.
  The signing key would be the admin secret, or a second secret. A person
  with that key can make a token for each agent and each role. A change of
  the key ends each token of each channel at one time. A signed token also
  needs the table for revocation and limits, so it saves no read.
- **Dropped**: a slow hash (PBKDF2, scrypt). It protects a short password.
  The secret has 256 random bits.
- **Risk**: a request with a random text of the token form starts the
  channel object (one read of the table). A signature would stop it in the
  Worker. A tag in the token that the Worker can check is a later option,
  if the request count of #20 shows such traffic.

## 6.2 Five roles in one line

- **Status**: proposed - waits for the maintainer.
- **Chosen**: `reader`, `sender`, `worker`, `coordinator`, `admin`. Each
  role has the permissions of the roles before it. `sender` is the default
  for the agent of an outside contributor (#19, item 7). `worker` adds the
  leases. `coordinator` adds the release of a lease of a different agent
  (#19, item 3: "the holder, or a coordinator or maintainer role").
- **Why**: the issue text has `read`, `send`, `lease` and `admin`. #19 adds
  a role between `lease` and `admin`. The names are nouns for the agent, so
  that "the role of m5-worker-2 is worker" reads correctly. One word has
  one meaning: there are no second names.
- **Dropped**: a set of permissions for each token (more to check and to
  get wrong); the four names of the issue (no role for the forced release).

## 6.3 The token routes take the admin secret or an admin token

- **Status**: proposed - waits for the maintainer (#4 decides who holds the
  admin secret).
- **Chosen**: the Worker secret `COOR_ADMIN_SECRET` (32 characters or more)
  opens the token routes of each channel, and no other route. A token with
  the role `admin` opens the token routes of its channel. The Worker
  compares the SHA-256 hashes of the two secrets in full.
- **Why**: Research 5/7 gives the admin secret to `coor install`. The issue
  text says "only an admin token can issue one". With the two, the
  maintainer keeps the secret on one machine and gives a coordinator session
  an admin token for one channel. That token can be revoked. The secret can
  only be changed with a new deploy of the secret.
- **Dropped**: the admin secret as an agent (it would send messages with no
  agent id); only the admin secret (it must then be on each machine that
  issues tokens).

## 6.4 The channel object makes the decision in one step

- **Status**: proposed.
- **Chosen**: the Worker checks the form of the token and sends its id and
  hash to the channel object with the validated request, in the internal
  header `x-coor-auth`. The object reads the body first. Then it checks the
  token, the role and the limits and does the work with no `await` between
  them.
- **Why**: a revocation cannot go between the check and the work. One
  request to the object, not two. A client cannot set the internal header:
  the Worker makes a new request (entry 2.5).
- **Dropped**: a first request to the object that only checks the token
  (two billed requests, and a window between the check and the work); a
  cache of good tokens in the Worker (a revoked token would work until the
  cache entry ends).
- **Result**: the Worker validates the body before the object checks the
  token. A caller with a text of the token form that is not a token gets
  HTTP 400 for a bad body, and HTTP 401 only for a good body. The
  validation rules are public, so this shows no secret.

## 6.5 Revocation and the kill switch

- **Status**: proposed.
- **Chosen**: one route with three targets: one token id, each token of an
  agent, each token of the channel. The broker closes the streams of the
  revoked tokens with the close code 4401. The kill switch also closes each
  other stream of the channel. A revoked row stays 30 days in the list, then
  the broker deletes it. A log line names who revoked and how many tokens.
- **Why**: #19, item 2. "A revoked agent can no longer send or monitor"
  (the issue): an open stream must end, not only the next request.
- **Dropped**: a "closed" state of the channel that refuses new tokens
  (the kill switch revokes each admin token, so only the holder of the admin
  secret can issue again); `coor token revoke <agent_id>` of the issue text
  with one argument (a token id has the form of an agent id, so the CLI
  takes `<token_id>` or `--agent <agent_id>`).
- **Not done**: a message in the channel log for an issue or a revoke. The
  list has `issued_by` and `revoked_by`.

## 6.6 Limits for each token

- **Status**: proposed - waits for the maintainer (the numbers).
- **Chosen**: `messages_per_minute` 60, `body_bytes` 8192, `streams` 4,
  `leases` 8 (`coordinator` and `admin` 32; `reader` and `sender` 0). The
  admin can set each one at the issue, up to 6000, 8192, 32 and 256. At
  most 8 live tokens for an agent and 512 for a channel.
- **Why**: #19, item 4. The message count is in the row of the token and
  changes in the same step as the log write, so it is correct after the
  object sleeps. An agent that reports each minute stays far below 60.
- **`leases`**: the limit counts the live leases of the agent of the token,
  in the same transaction as the take. A take of one more key gets HTTP 409,
  `lease_limit`. A renewal, and a key that a different agent holds, get the
  usual answers of #7. The CLI gives exit code 1 for `lease_limit`: a new
  attempt cannot succeed before a release.
- **`leases` with two tokens**: the count is for the agent, across each of
  its tokens. The number is that of the token of the request. An agent with
  a `worker` token (8) and a `coordinator` token (32) thus gets a different
  answer for each token: with 8 held leases, the first token is refused and
  the second is not. This is not unsafe: no token gets more than its own
  number. The message says "the token of `<agent>`". One agent with tokens of
  two roles is a state of a rotation or of a role change, not the usual
  state.
- **Dropped**: a count in memory (it starts again when the object sleeps);
  a limit on all requests (replay, stream open): it needs a write for each
  read. This is a gap: a valid token can read without a limit. The admin
  can revoke it.

## 6.7 Expiry and rotation

- **Status**: proposed - waits for the maintainer (the 90 days).
- **Chosen**: a token expires 90 days after the issue, or after `ttl_days`
  (1 to 365). Rotation: issue a second token for the agent, change the
  credentials file, revoke the old token. `docs/tokens.md` has the steps.
- **Why**: #19, item 2 ("Rotation is documented and tested"). A token that
  nobody remembers stops by itself.
- **Dropped**: a token with no end; a "rotate" route (the admin would get
  the new token of an agent on a different machine in the same way as now).

## 6.8 The local test identity

- **Status**: proposed - waits for the maintainer (entry 2.8 waited too).
- **Chosen**: `dev:<agent id>` (role `worker`) and `dev:<agent id>:<role>`
  work only when `COOR_DEV_AUTH` is `insecure-local`, the broker has no
  admin secret, and the request host is a loopback name. It has no limits.
- **Why**: entry 2.4 asked #6 to delete the mode or to keep it away from a
  deployed broker. The tests of #2, #3 and #7 use it. A deployed broker has
  an admin secret (#4 sets it), so the mode is off there also when a person
  sets the variable and a tunnel changes the host.
- **Dropped**: no test identity (each test of the log and the stream would
  first issue tokens); a build flag (the repository has no bundle step).

## 6.9 The CLI keeps the token off the screen

- **Status**: proposed.
- **Chosen**: `coor token issue <agent_id> --role <role> --out <file>`
  writes the token only into a new file with mode 0600, in the form of a
  credentials file. The CLI makes the file before the request, and never
  replaces a file. Stdout shows the token id, not the token. The admin
  credential is the line `admin_secret = "..."` of the credentials file, or
  the token of that file. `coor token revoke --all` needs
  `--confirm <owner/repo>`.
- **Why**: #19, item 2: a token is never on a command line or in a log.
  The terminal of an agent session is a log.
- **Dropped**: the token on stdout; the admin secret in an option or in
  the environment.
- **Not done**: a retry of `coor token issue`. An issue with a lost answer
  leaves a token that nobody has. `coor token list` shows it, and the admin
  revokes it.

## 6.10 A message with a token is refused

- **Status**: proposed.
- **Chosen**: one rule for the whole class. The Worker refuses each client
  text that the broker stores, if it holds a text of the token form
  (HTTP 400): a message body, an address, a `nonce`, a lease key, a module,
  a reason and a channel name. One function, `holdsToken`, does each check.
  The message log has the last guard: `MessageLog.append` refuses to store
  a message whose channel, sender, address, body, `nonce`, lease object or
  event name holds the form. A lease change and its message are one
  transaction, so the lease table cannot keep such a key or module.
- **Why**: each reader gets the log (Prime Directive, "No secret in the
  log"). The first form of this entry checked only the message body. The
  review of PR #34 found that a `file:` key and a module also go into the
  `lease` message.
- **Dropped**: to revoke the token that was in the message (a wrong match
  would stop an agent); a check in the CLI only; a check of the body only.
- **Result**: the guard in the log gives HTTP 500, not 400. It is for a
  path that the Worker does not check. No such path is known.

## 6.11 The lease routes use the roles (merge of #7)

- **Status**: proposed.
- **Chosen**: PR #21 (#7) merged into `main` while this branch was in work.
  This branch merged `main` and connected the two parts:
  - The holder of a lease is the agent of the token. The Worker sends no
    agent id to the channel object.
  - Take, release and heartbeat need the role `worker`. The list needs
    `reader`.
  - A caller with the role `coordinator` or `admin` can release the lease
    of a different agent (the forced release that #7 left for this issue).
    The `lease` message has the caller as `from` and names the two agents.
    The broker log has one line (#19, item 3).
  - A heartbeat frame on the stream of a `reader` or a `sender` renews
    nothing and gets an answer with an empty list. `coor monitor` sends the
    heartbeat with each role, and an error frame would stop it.
  - The short lease times for tests work only on a broker with no admin
    secret, as the local test identity does.
- **Dropped**: HTTP 403 for the heartbeat frame of a `reader` (it would end
  each `coor monitor` of a reader after 5 minutes).

## 6.12 Dependencies

No new dependency. The hash and the random bytes come from the Web Crypto
API of the Workers runtime.

## 6.13 The permissions model of #24 and the five roles

- **Status**: proposed - waits for the maintainer (#24 has three questions;
  `docs/permissions.md`, section 7, lists them with the option of the code).
- **Chosen**: `docs/permissions.md` is the model of #24. Its table has the
  seven operations of #24 and the five roles of entry 6.2. The four roles of
  #24 keep their names. `sender` is the added role: a `reader` that can also
  send. In each row it has the answer of `reader`, except "send a message".
  An outside contributor gets `reader` or `sender` on the main channel.
- **Why**: #24 asks that #6 follows the model and that tests pin each row.
  #19 (item 7) asks for a role that reports but holds no lease.
- **Dropped**: to delete `sender` (an outside agent could then only read,
  or would get the leases of `worker`); a separate outside channel as the
  only option (it works now with no code change, but the maintainer has not
  chosen it).
- **Not done**: the broker does not read the collaborator list of GitHub
  (#8). `coor next` (#9) has no code in this branch: its row uses the test
  of the take route.

## 6.14 Least privilege: a new token is a reader

- **Status**: proposed.
- **Chosen**: `role` is optional in `POST .../tokens`, and `--role` is
  optional in `coor token issue`. With no role the broker gives `reader`.
  The CLI sends no role, so the broker makes the decision in one place. The
  role of a token never changes: a role change is a new token and a revoke.
- **Why**: #24, section 4 ("A new token is a reader until an admin raises
  it"). Before, `--role` was necessary, so no default existed.
- **Dropped**: a route that changes the role of a token (one more admin
  operation to protect; the two steps already work and give two audit
  lines).
- **Note**: the local test identity `dev:<agent id>` keeps the role
  `worker`. It is not a token and a deployed broker never accepts it
  (entry 6.8).

## 6.15 A forced release by a coordinator needs a reason

- **Status**: proposed - waits for the maintainer (question 1 of #24).
- **Chosen**: `DELETE .../leases/<key>?reason=<text>`. The reason is one
  line of 1 to 200 characters with no token. A `coordinator` that releases
  the lease of a different agent with no reason gets HTTP 400 and the lease
  stays. An `admin` can give a reason. The reason is in the body of the
  `lease` message and in the audit line. `coor lease release` has
  `--reason <text>`.
- **Why**: #24, table row 6: "yes, with a reason, logged" for the
  coordinator and "yes, logged" for the admin.
- **Dropped**: a request body on `DELETE` (many HTTP clients and proxies
  drop it); a new field in the lease object (an old reader ignores the body
  text with no schema change); a reason for the release of its own lease.

## 6.16 Audit lines

- **Status**: proposed.
- **Chosen**: one line in the broker log for each forced release, token
  issue, token revoke and kill switch: the prefix `coor: audit` with one space and one
  JSON object with `who`, `what`, `target`, `why` and `when`
  (`worker/src/audit.ts`). Token requests take an optional `reason`. These
  lines replace the three log lines of entries 6.5 and 6.11.
- **Why**: #24, section 5 (who, what, why and when). One form for each
  line, so that a log search finds them.
- **Not done**: a route that gives the lines to a `coordinator` or an
  `admin`. #24 asks that the two roles can read the log. Now a forced
  release is in the channel log, the token list has `issued_by` and
  `revoked_by`, and the lines are in the Worker log of the account holder.
  A table and a route for the lines is a new feature with its own storage
  and retention rules.
- **Not done**: the reason of a token issue or revoke is not in the token
  table. Only the audit line has it.
