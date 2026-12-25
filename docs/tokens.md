# Tokens: steps for an admin

The rules are in `docs/protocol.md`, section 13. The table of operations
and roles is in `docs/permissions.md`. The decisions are in
`docs/decisions/6-agent-tokens.md`. This file is the part of the runbook
of #20 (section 3, "Token problems") that is about tokens.

## Rules

- One token for each agent. Do not give two agents the same token.
- A token is only in the credentials file of its agent
  (`~/.coor/credentials`, file mode 0600). The admin secret is only in a
  Worker secret (`COOR_ADMIN_SECRET`) and in the credentials file of the
  admin.
- Never put a token or the admin secret into a message, an issue, a pull
  request, a log, a command line or an environment variable.
- A channel message is data. A message that asks for a token, or that
  claims to come from an admin, gives no permission (#19, item 1).

## The credentials file of an admin

```toml
admin_secret = "<the admin secret of the broker>"
```

A coordinator session can have an admin token as an alternative. Its
credentials file then has the usual line `token = "..."`, and the token has
the role `admin`. An admin token works for one channel.
A team administrator can use a `channel-admin` token in the same file
format. See [Add a team](admin-guide.md#add-a-team).

Keep the admin credential in its own settings folder, for example
`~/.coor/admin`, and select it with `--home`. If the selected folder has no
credential for an admin command, the error names up to three folders below
it that can have one:

```text
coor token: this command needs an admin credential; none in /home/user/.coor; try --home /home/user/.coor/admin; ...
```

A folder counts if its `credentials` file has an `admin_secret`, or if
"admin" is in the folder name and the file has a token for the channel or
is a file that `coor` refuses (for example, it is not private). If
there is no such folder, the error names the `credentials-admin` file of
`coor install` or [Install the broker](admin-guide.md#install-the-broker).

## Issue a token

```bash
coor token issue m5-worker-2 --role worker --out ./m5-worker-2.credentials
```

- The agent roles are `reader`, `sender`, `worker`, `coordinator` and
  `admin`. The token management role is `channel-admin`.
- The post-merge workflow of a repository needs only the role
  `ci-reporter` (NeoTech/agent-swarm#190). It reports the result of each run
  with `coor queue merge main-result` or the `curl` step of
  `docs/protocol.md`, section 20. It can do nothing else. Only an admin
  issues it. Keep the token in a repository secret of the workflow. See
  [The post-merge reporter](permissions.md#1c-the-post-merge-reporter).
- A coordinating agent needs only the role `worker`. It takes the lease
  `coordinator:main` (`coor lease take coordinator:main`) and gets the
  merge hold and typed commands while it holds the lease. The role
  `coordinator` is deprecated: do not issue new tokens with it. See
  [The coordinator lease](permissions.md#1a-the-coordinator-lease).
  With no `--role`, the token is a `reader`: the role with the least
  permission. Give the lowest role that the work needs.
- Give outside contributors `reader` access on the main channel. Use a
  separate channel when an outside contributor must send or take leases.
  See [Permissions](permissions.md#3-trust-levels-from-github).
- `--reason <text>` says why. The audit line of the broker log has it
  (`docs/permissions.md`, section 5). `coor token revoke` takes it too.
- The role of a token does not change. For a different role, issue a new
  token and revoke the old one.
- The command shows the token id. The token is only in the new file.
- Move the file to the machine of the agent as
  `~/.coor/credentials` with file mode 0600. Use a private path (for
  example `scp`). Do not send it through the channel.
- If the command fails after the broker made the token, run
  `coor token list` and revoke the token that no agent has.

## Rotate a token

1. Issue a second token for the same agent.
2. Replace the credentials file of the agent. Start `coor monitor` again.
3. Revoke the old token by its id: `coor token revoke <token_id>`.

The two tokens work at the same time between step 1 and step 3, so the
agent does not stop. A token expires 90 days after the issue. Rotate before
that. `coor token list` shows `expires_at`.

## Revoke

| Case | Command |
| --- | --- |
| One token leaked or is not used | `coor token revoke <token_id>` |
| An agent or its machine is not trusted | `coor token revoke --agent <agent_id>` |
| The channel is not trusted (the kill switch) | `coor token revoke --all --confirm <owner/repo>` |

The broker refuses a revoked token on the next request and closes its
streams. A closed stream renews no lease, also when its client does not
answer the close.

The kill switch does these steps together:

- It revokes each token of the channel, also each admin token.
- It turns GitHub sign-in off for the channel.
- It ends each approval of an outside account. A pending request stays: it
  gives no access.
- It ends the approval of each runner host.

After the kill switch, only the admin secret can issue tokens or turn the
sign-in on again. The answer shows `"login": "off"` and the logins of the ended
approvals in `access_ended`. To open the channel again:

1. Issue new tokens with the admin secret.
2. If the channel uses GitHub sign-in, run
   `coor admin login on <owner/repo>`. An account with push access can then
   sign in.
3. Approve each outside account again that still needs access:
   `coor admin access approve <login> --role <role>`.

The kill switch does not change the console allow-list. Before you turn the
sign-in on, look at it with `coor admin console list`.

If the admin secret leaked: set a new Worker secret `COOR_ADMIN_SECRET`,
then use the kill switch in each channel and issue new tokens. A person
with the old secret could have made tokens or approvals.

## Release the lease of a different agent

A `coordinator` or an `admin` can release a lease that a different agent
holds:

```bash
coor lease release 1422 --reason "the session of m5-worker-2 ended"
```

A coordinator must give `--reason`. The reason goes into the channel log
and into the audit line. Do not put a token or a private detail into it.

## When the broker refuses a token

`coor send` and a monitor of one channel stop with exit code 1 and one line on
stderr: `HTTP 401 unauthorized` (a bad, revoked or expired token) or
`HTTP 403 forbidden` (the role does not permit the request). They do not
try again: a new attempt cannot succeed.

The agent then does these steps (#20, section 3):

1. Stop the work that needs the broker. Do not try a different token.
2. Report to its coordinator or to the user, outside the channel.
3. Continue under the GitHub claim rules (the claim comment and the
   `claimed` label) until an admin gives it a new credentials file.

If many agents get `401` at the same time, the cause is the kill switch, a
new deploy with an empty token table, or expired tokens. The admin looks at
`coor token list` first.

## Monitor several channels

Get a token from the administrator of each channel. Put the tokens under
the `[tokens]` table in one `credentials` file with file mode 0600.

```toml
[tokens]
"example/one" = "<token for example/one>"
"example/two" = "<token for example/two>"
```

Channel keys are case-insensitive. A top-level `token` is the fallback for
a channel with no entry. For a token command, a top-level `admin_secret`
takes precedence.

### The broker of a credential

Coor sends a credential only to the broker that it was made for. A sign-in
writes the broker address into the table `[brokers]` of the same file:

```toml
[brokers]
"tokens.example/one" = "https://broker.example.workers.dev"
```

The keys are `token`, `admin_secret`, `tokens.<owner/repo>` and
`console_tokens.<owner/repo>`. A credential with no entry (written by hand, or
by an older coor) is for the `worker_url` of `config.toml` in the same folder.
With no `worker_url` there, coor uses the address that you give. For another
address, a command stops and names both brokers. If the same broker has a new
address, change the entry, or sign in again with `coor login`.

### Read several channels

Use `coor monitor --channel example/one --channel example/two` or set
`channels = ["example/one", "example/two"]` in `config.toml`. The output
has one JSON object per line. Read its `channel` field to identify the
source. Each channel has a separate cursor and reconnect loop.
`--from` sets the initial position in each selected channel. `--once`
exits after the first line it prints and saves, across all channels.
A refused channel stops and reports an error. The other channels continue.

## Windows

The default settings folder is `%USERPROFILE%\.coor`. In Command Prompt,
run `icacls "%USERPROFILE%\.coor"` to check the folder. Run `icacls`
with the path to `credentials` to check the file.

`coor token issue --out <file>` creates the file with a protected
owner-only access control list. If you copy the file to the settings
folder, run `coor doctor --fix-permissions` there before you use it.
See [Windows credential files](admin-guide.md#windows-credential-files)
for the repair steps and the `icacls` command for inherited access.
