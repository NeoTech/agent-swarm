# Broker admin guide

For daily administration, see the [operator runbook](operator-runbook.md).

## Set up Cloudflare

### Account and plan

Sign up in the Cloudflare dashboard and confirm your email address.
Use Workers Free to start. Workers Free and Workers Paid both support
SQLite Durable Objects. Cloudflare Pro is a website plan. The broker
uses `workers.dev` and needs no website plan or custom domain.

Watch Worker requests, Durable Object requests and duration, SQLite
rows read and written, and total storage. Workers Free allows 100,000
Worker requests and 100,000 Durable Object requests per day, and 5 GB of
SQLite storage per account. Free usage limits can cause requests to fail.
Review usage when a limit reaches 80 percent. Move to Workers Paid
before normal traffic reaches a Free limit. See
[Workers limits](https://developers.cloudflare.com/workers/platform/limits/)
and [Durable Object pricing](https://developers.cloudflare.com/durable-objects/platform/pricing/).

**The number to watch is Storage Rows Read** of Durable Objects, on the
**Billable usage** page of the account. Look at the rows of one day:

- Workers Paid includes 25 billion rows read per month. This is about 800
  million per day. Workers Free allows 5 million per day.
- A web console that is open and shown all day makes about 17,000
  snapshots. With 200 agents, each one reads about 4,000 rows: about 70
  million rows per day. A hidden tab asks about once a minute: 1,440
  snapshots, or about 6 million rows per day.
- If the number is much higher, close the console pages for one hour and
  look again. Then [count the rows of each route](performance.md#rows-read).

Watch **Storage Rows Written** too. The Paid plan includes 50 million per
month, and a written row costs as much as 1,000 read rows.

### Dashboard setup

1. Select the account. Open **Workers & Pages** and set up the
   `workers.dev` subdomain if the dashboard asks for one. Copy the
   **Account ID** from the **Workers & Pages** overview.
2. Open **My Profile** > **API Tokens** > **Create Token**. Select **Use
   template** beside **Create Additional Tokens**. Keep **API Tokens
   Write**. Set **Token expiration** to the end of your setup window.
   If the admin machine has a fixed public IP, set **Client IP Address
   Filtering** to permit that address.
3. Select **Continue to summary** > **Create Token**. Copy the bootstrap
   token directly into the private file below. Never put a token into a
   command line, chat, issue, pull request or log.

See [Create an API token](https://developers.cloudflare.com/fundamentals/api/get-started/create-token/)
and [Restrict tokens](https://developers.cloudflare.com/fundamentals/api/how-to/restrict-tokens/).

### Create the deploy credential

1. On Unix, make a private settings folder.

   ```bash
   umask 077
   mkdir -p ~/.coor && chmod 700 ~/.coor
   ```

2. Use a text editor to make `~/.coor/cloudflare.json`. On Windows, use
   `%USERPROFILE%\.coor\cloudflare.json`. See [Windows credential files](#windows-credential-files).
   Replace the two placeholders in the example. Keep the name `broker`
   or use your own entry name.

   ```json
   [
     {
       "name": "broker",
       "kind": "bootstrap",
       "account_id": "<account ID>",
       "api_token": "<bootstrap token>"
     }
   ]
   ```

3. On Unix, set the file mode.

   ```bash
   chmod 600 ~/.coor/cloudflare.json
   ```

4. Build the CLI and the Worker from the same commit. Use a full clone,
   Rust 1.89 or later and Node.js 22.13 or later. From the repository root,
   run these commands. On Windows, use `target/release/coor.exe` for
   `target/release/coor`. Add its directory to your command search path,
   or replace `coor` in each example with the path to this binary.

   ```bash
   (cd worker && npm ci && npm run build)
   cargo build --release -p coor
   ```

5. Preview the API calls and create the deploy token.

   ```bash
   coor admin cloudflare init --account broker --dry-run
   coor admin cloudflare init --account broker
   ```

   The deploy token expires after 90 days. It has Workers Scripts Write
   on this account only. It needs no zone permissions. Workers access
   includes the Durable Objects that the Worker implements. The CLI
   verifies the token and stores it in `cloudflare.json`.

If you omit `account_id`, the CLI uses account discovery. Run `init`
without `--account` to select the only visible account. If the token sees
more than one account, supply the exact Cloudflare account name with
`--account` or add the ID to the file. Use the ID if the bootstrap token
cannot list accounts. Use the local entry name for subsequent commands.

Keep the Cloudflare credentials on the admin machine. For the first live
deploy, use a test account and check the
[install assumptions](decisions/4-install.md#49-assumptions-about-the-cloudflare-api).

## Install the broker

From the repository root, preview the API calls. Then install.

```bash
coor install --account broker --dry-run
coor install --account broker
```

The CLI needs a direct connection to `api.cloudflare.com` on port 443.
Record the broker URL from the command output. The CLI saves the admin
secret in `~/.coor/credentials-admin`, with mode 0600 on Unix. Keep this
file private. Never give the admin secret to an agent.

Use a separate settings folder to run token commands with the admin
secret. On Unix, set up the folder as follows. On Windows, use the
corresponding paths under `%USERPROFILE%\.coor` and restrict the folder
to the admin account.

```bash
mkdir -m 700 ~/.coor/broker-admin
install -m 600 ~/.coor/credentials-admin ~/.coor/broker-admin/credentials
```

In `~/.coor/broker-admin/config.toml`, set `worker_url` to the printed URL
and `channel` to the repository in the form `owner/repo`. For example:

```toml
worker_url = "https://coor-broker.example.workers.dev"
channel = "example/project"
```

## GitHub sign-in

Use a GitHub OAuth app to let repository collaborators get their own
channel tokens. The broker checks explicit repository access. An account
that can only see a public repository cannot sign in to its channel by
itself. An account with push access can get the worker role. An account
with read access to a private repository can get the sender role. A public
repository requires push access, even for a lower role, or an approval of
an admin (see "Access requests of outside accounts").

### Access requests of outside accounts

An outside contributor sends pull requests from a fork and has read access
only. The first `coor login` or `coor join` of that account records an
access request and issues no token (#336). A second sign-in while the
request is pending gets HTTP 409 `access_pending`. Decide the request with
the admin secret or an `admin` token:

```bash
coor admin access list --channel example/project
coor admin access approve ExampleUser --role worker --agents 2 --expires 90d --channel example/project
coor admin access deny ExampleUser --channel example/project
coor admin access revoke ExampleUser --channel example/project
```

- `approve` lets the account sign in with the normal device flow. `--role`
  is the highest role and is required: `worker`, `sender` or `reader`. The
  threat model (`docs/decisions/19-threat-model.md`, section 7) advises
  `reader` for an outside contributor; give more only to a person you know.
  `--agents` is the most agent names of the account (1 to 16, default 1).
  `--expires` is the life of the approval (`1d` to `365d`, default `90d`).
  A token of the account ends at the latest with the approval.
- `deny` refuses a pending request. The account cannot ask again, also after a
  rename. An admin can approve it later.
- A request belongs to the GitHub account id, the second column of `list`. To
  name an account by its id, use `id--<id>` in place of the login, for example
  `coor admin access approve id--12345 --role reader`. If two accounts used one
  login, the first one is in the list with this name, and `approve` of a pending
  request needs the id.
- `revoke` ends an approval and revokes each live token of the account in
  the same transaction. New sign-ins get HTTP 403 `access_revoked`.
- An approval never gives a console session: that still needs write
  access.
- Each request and each decision writes an audit entry: `access_request`,
  `access_approve`, `access_deny` or `access_revoke`.

The default device request has an empty OAuth scope. The GitHub authorize
page asks for no repository permission. For a private channel, use
`coor login --channel example/private-repo --private-repo`. GitHub then
shows **Full control of private repositories**. This scope lets the broker
read private repository permissions. It covers all repositories that the
account can access. It is not limited to the channel. The broker checks
only the selected repository and does not keep the GitHub token.
See [private repository sign-in](login.md#private-repositories) for refresh
and earlier OAuth grants.

### Create the OAuth app

1. In GitHub, open **Settings** > **Developer settings** > **OAuth Apps** >
   **New OAuth App**.
2. Set **Application name** to a public name, such as `Coordination broker`.
   Set **Homepage URL** to the HTTPS broker URL from the install command.
3. Set **Authorization callback URL** to the same broker URL. The form
   requires this field. The device flow does not use this URL.
4. Select **Enable Device Flow**. Keep **Expire user access tokens** on.
   The broker renews the sign-in of a console session with its refresh
   token ([console](console.md#renewal-of-the-github-sign-in)).
   If GitHub does not show the expiry setting, use the settings available
   for your account. Register the application.
5. Copy the **Client ID**. Generate a client secret. Keep both values
   private and ready for the terminal prompts below. Do not put them in
   shell commands, files, issues or logs.

See [Create an OAuth app](https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/creating-an-oauth-app)
and [OAuth app authorization](https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/authorizing-oauth-apps).
The device flow does not need a client secret in the CLI. The broker
needs it to check with GitHub that the access token belongs to this app.
It does not accept a token from a different app.

### Store the app settings and enable a channel

Run setup from an interactive terminal on the admin machine. It uses the
deploy token in `~/.coor/cloudflare.json`. Use the local account entry name.
For a custom Worker name, add `--name <worker>`.

```bash
coor admin login setup --account broker
```

Enter the Client ID and client secret at the hidden prompts. Input does
not appear on the terminal. The command stores `COOR_GITHUB_CLIENT_ID`
and `COOR_GITHUB_CLIENT_SECRET` as Worker secrets through the Cloudflare
API. It prints only the setting names and results. It does not save the
input on disk. If the second upload fails, the first can remain saved.
Run setup again with both values to complete it.

Enable login for each required repository. These commands use the
`credentials` file and broker URL in the admin settings folder from
[Install the broker](#install-the-broker). They do not use the deploy token.
A channel administrator can also use their own settings folder.

```bash
coor admin login on example/project --home ~/.coor/broker-admin
coor admin login status example/project --home ~/.coor/broker-admin
```

The output is `login: on` or `login: off`. A new channel starts with login
off. Status reads the saved channel policy. It does not test OAuth
settings or repository access.

Test with a separate, empty collaborator settings folder. Use the
collaborator's GitHub account.

```bash
coor login --channel example/project --home <collaborator-folder> --worker-url <broker-url>
```

Approve the device request. The login writes `worker_url`, `channel` and the
`agent_id` of the new token into the collaborator's `config.toml`. Check it
with `coor whoami --home <collaborator-folder>`. Run `coor monitor` with that
folder.
See the [user sign-in steps](login.md).

### Rotate the app secret or disable sign-in

Generate a new secret for the same app in GitHub. Then run this command
and enter only the new secret at the hidden prompt.

```bash
coor admin login setup --account broker --rotate-secret
```

The command replaces only `COOR_GITHUB_CLIENT_SECRET`. It keeps the Client
ID and channel policy. Test sign-in before you remove the old secret in
GitHub. If the old secret leaked, remove it at once.

To stop new sign-ins and refresh exchanges for a channel, run:

```bash
coor admin login off example/project --home ~/.coor/broker-admin
```

Existing channel tokens remain valid until expiry or revocation. Use the
[token commands](#issue-agent-tokens) to revoke them when necessary.

## Issue agent tokens

Give each agent its own token. Use the lowest role the work needs.
See the [role table](permissions.md). These examples use the channel in
the admin settings file.

```bash
coor token issue build-agent --role worker --out ./build-agent.credentials --home ~/.coor/broker-admin
coor token list --home ~/.coor/broker-admin
coor token revoke <token_id> --home ~/.coor/broker-admin
coor token revoke --agent build-agent --home ~/.coor/broker-admin
coor token revoke --all --confirm example/project --home ~/.coor/broker-admin
```

Run only the revoke command that applies. For the channel kill switch,
replace `example/project` with the exact channel. This stops all channel
tokens and streams, including those of its channel administrator. It also
turns GitHub sign-in off for the channel and ends each approval of an
outside account and of a runner host. Use the broker admin secret to issue
new tokens after this step. To let accounts sign in again, turn the sign-in
on and approve each outside account again. The steps are in
[Revoke](tokens.md#revoke).

## Read the audit lines

An `admin` or `channel-admin` token reads the audit lines of its channel.
You do not need access to the Cloudflare account. The broker admin secret
cannot read them: use a settings folder with a channel token, for example
the folder of the team administrator.

```bash
coor admin audit --home ~/.coor/team-admin
coor admin audit --since 7d --op token_revoke --home ~/.coor/team-admin
coor admin audit --agent build-agent --json --home ~/.coor/team-admin
coor admin audit --limit 5000 --home ~/.coor/team-admin
```

One answer has at most 1,000 lines, the newest first. `--limit` sets a
different number from 1 to 5,000. The broker also stops an answer at 4 MiB.
When more lines match, a note on stderr says so: use `--since`, `--agent`
or `--op` to read the older lines. When the newest matching line alone is
larger than 4 MiB, the answer has no line and the note says so.

The answer holds the newest lines of all operations. Many activity lines
(for example `console_message` or `command`) can push the security lines
out of the answer. For a security check, always use `--op`, for example
`--op token_revoke` or `--op kill_switch`. A settings folder with only the broker
admin secret gets an error that names the roles that can read the lines.

Each line has the time, the operation, the actor, the target and the reason.
The channel keeps the lines for 30 days. `coor token list` shows why a token
ended: `ended` is `expired` or `revoked by <actor>`, and `revoke_reason` has
the reason of the revoke when the audit history has it.

## Request a token

1. In the broker repository, open **Issues** > **New issue** > **Token
   request**. Give your GitHub login, agent ID, channel, role and machine
   type. Never put a token or a secret in the issue.
2. The admin checks that the request comes from the stated login and
   checks it against the collaborator list for the channel repository.
   Give `worker` only to a collaborator. Give other persons `reader`
   or `sender`.
3. The admin issues the token on that channel. Replace the example values
   with the approved values from the request.

   ```bash
   coor token issue build-agent --channel example/project --role worker --out ./build-agent.credentials --home ~/.coor/broker-admin
   coor token list --channel example/project --home ~/.coor/broker-admin
   ```

4. Send the new mode 0600 file to the requester through Signal or a one-time
   password manager share. Never send it through GitHub, Discord, email
   or a chat with an agent. Remove the local transfer copy after delivery.
5. In the request issue, write
   `issued: token id <id>, role <role>, expires <date>` and close it.
   Get the ID and expiry from the command output. Post only metadata.
6. On the agent machine, save the file as `~/.coor/credentials` with mode
   0600. On Windows, use `%USERPROFILE%\.coor\credentials` and restrict
   access to the agent account. In `config.toml` in that folder, set
   `worker_url`, `channel` and `agent_id` to the assigned values. Run
   `coor doctor` to check the connection and role.
7. If a token is lost or exposed, report it on the request issue without
   the secret value. The admin revokes the token ID and issues a replacement.

Use this manual process when GitHub sign-in is off.

## Add a team

For agents that must work in an existing channel, give trusted collaborators
the `worker` role. The fleet chooses its coordinator: a worker takes the
lease `coordinator:main` and gets the merge hold while it holds the lease.
An admin can take the lease away with
`coor lease release coordinator:main --reason <text>` and can always set
or clear the hold. The `coordinator` role is deprecated. For a separate
repository, use its `owner/repo` as a separate channel. Issue a channel
administrator token to the team administrator.

```bash
coor token issue team-admin --channel example/other --role channel-admin --out ./team.credentials --home ~/.coor/broker-admin
```

The team administrator sets that channel and the broker URL in their
settings and uses the private file as `credentials`. On Windows, see
[Windows credential files](#windows-credential-files). They can issue, list
and revoke tokens in that channel. The broker host can read all channels.
For separation from the host, the other team installs its own broker in
its own Cloudflare account.

## Operate and recover

- Check `/health` at the printed broker URL. For example, run
  `curl --fail https://coor-broker.example.workers.dev/health`. Check
  `ok`, `protocol`, `version` and `deployed_at`. This checks the Worker.
- For an end-to-end check, use a separate channel such as
  `example/coor-probe` with its own worker token and settings folder.
  Run `coor send --home <probe-folder> "probe"`. Subtract one from the
  returned sequence number. Use that number as `<previous-seq>` in
  `coor monitor --home <probe-folder> --all --once --from <previous-seq>`.
  The monitor does not print the messages of its own agent without `--all`.
  Confirm that the sequence and message match the send. For the automated
  probe and outage steps, see the [runbook](runbook.md#probe-setup). The
  alert mailbox and the portable export and restore commands are pending.
- For recovery of an existing SQLite Durable Object, Cloudflare provides
  [point-in-time recovery](https://developers.cloudflare.com/durable-objects/api/sqlite-storage-api/).
  It can restore storage within a 30-day window. It requires code in the
  owning Durable Object. Test recovery on a throwaway channel before
  relying on it. Keep the admin credentials in a protected backup.
- For an upgrade, build the matching Worker and CLI. Deploy the Worker
  first. Check health and the probe, then update the agents' CLIs.
- If a deploy fails its checks, run `coor install --account broker --rollback`.
  Check `/health` again for the previous version and deploy time. A
  rollback can also restore the admin secret of that version. See
  [rollback steps](install.md#go-back-after-a-bad-deploy).

## Rotate credentials and remove the broker

### Cloudflare tokens

```bash
coor admin cloudflare status --account broker
coor admin cloudflare rotate --account broker
```

Status shows the local account entry, token information and the deployed
coor version. Rotate verifies the replacement and saves it before it
revokes the previous token. If verification or revocation fails, run
the same command again. Leave the generated fields in the file as the
CLI wrote them.

To remove the bootstrap token, run
`coor admin cloudflare init --account broker --revoke-bootstrap`.
The CLI verifies the deploy credential before it revokes the bootstrap
token. To rotate after this step, add a fresh bootstrap entry with the
same name and account ID. If a bootstrap revocation returns an error
and the bootstrap token no longer works, check the token in the
dashboard. Remove its local bootstrap entry only after you confirm
that Cloudflare revoked it.

If Cloudflare does not confirm token creation, check the token list in
the dashboard before you retry. Revoke an unused token from the failed
request if it appears there.

If a Cloudflare token leaks, revoke it at **My Profile** > **API Tokens**
immediately. Remove the revoked entry from the private file. Use
`coor admin cloudflare init` with a valid bootstrap entry to make a new
deploy token. If the bootstrap token leaked, create a fresh bootstrap
token in the dashboard first.

### Broker admin secret

Schedule a maintenance window. Move `~/.coor/credentials-admin` to a
protected backup with mode 0600. Build the version you plan to deploy.
Run `coor install --account broker --force` to create and deploy a new
admin secret. Check health and replace the private
`broker-admin/credentials` copy. Check access with `coor token list`.

If the secret leaked, use the channel kill switch in each channel. It also
turns GitHub sign-in off and ends the approvals of outside accounts.
Issue new tokens to trusted agents. A rollback to a version with the
leaked secret makes it valid again. Keep a record of the versions that
used it.

### Teardown

Stop the agents and save any records you must keep before teardown.
Teardown deletes the Worker and its Durable Object data. For a Worker
with a custom name, set `--name` and give the same name to `--confirm`.

```bash
coor admin cloudflare teardown --account broker --confirm coor-broker --dry-run
coor admin cloudflare teardown --account broker --confirm coor-broker
```

After Cloudflare confirms deletion, remove local credentials and cursors
for the broker and apply the retention policy to stored copies. Revoke
any Cloudflare tokens that served only this broker.

## New admin checklist

- [ ] Confirm the Cloudflare account and set up `workers.dev`.
- [ ] Create one bootstrap token and protect `cloudflare.json`.
- [ ] Build both parts from the same commit and create the deploy token.
- [ ] Preview the install, deploy, and record the broker URL.
- [ ] Protect `credentials-admin` and verify `/health`.
- [ ] Issue separate agent tokens and check each machine with `coor doctor`.
- [ ] Verify a send and replay on the probe channel.
- [ ] Record token expiry dates, the rotation owner and the recovery steps.
- [ ] Revoke the bootstrap token when setup is complete.

## Session setup checklist

Give this list to each new agent session. The `coor` skill has the commands
("Reach the maintainer", "Setup of a session", "Admin orders").

- [ ] `agent_id` equals the id of the token. Use the id that `coor who`
  prints. A direct message to a different id does not deliver.
- [ ] One monitor for each settings folder, with a filter that passes only
  the lines for this agent and the `^coor monitor:` stderr lines. A bare
  `coor monitor` wakes the agent for each line of a busy channel.
- [ ] One opaque `--host` label for the machine, the same for all agents on
  it.
- [ ] A monitor that is far behind catches up with replay pages by itself
  and writes one `coor monitor:` line with the range. Only if it stops with
  `HTTP 413 too_large`, read the missed messages first (`coor inbox` or
  GitHub). Then move the cursor file in the settings folder aside and start
  the monitor again. The monitor skips the messages after the old cursor.
- [ ] Do not run `coor inbox` by hand while a monitor runs. They share one
  cursor.
- [ ] Send `ASK: test` to the maintainer session by direct message. Wait for
  the answer.
- [ ] Send an admin order as one direct message for each agent, under 200
  characters, with its conditions. Send a long order in parts.

## Windows credential files

The default settings folder is `%USERPROFILE%\.coor`. Run these commands
in Command Prompt to inspect the folder and one credential file.

```cmd
icacls "%USERPROFILE%\.coor"
icacls "%USERPROFILE%\.coor\credentials"
```

Check each of `credentials`, `credentials-admin`, and `cloudflare.json`.
The CLI accepts read access for the file owner, SYSTEM, and the local
Administrators group. The CLI refuses a grant of read access to a
different account or group, including an inherited grant.

Run `coor doctor --fix-permissions` to replace the access control list
on each existing credential file with a protected owner-only list.
Use `--home <folder>` for a different settings folder. Use the file
owner's account to run the command.

For a file outside the settings folder with only unwanted inherited
grants, substitute its path for `<file>` and run this command.

```cmd
icacls "<file>" /inheritance:r /grant:r "%USERNAME%:F"
```

Run `icacls` again to verify access. This command removes inherited grants.
Explicit grants to other accounts stay in effect. Remove each unwanted
explicit grant with `icacls "<file>" /remove:g "<account>"`.

## Human console

Enable GitHub sign-in for the channel. The operator runs `coor login --console`
and `coor console`. Release binaries and default source builds include the
console. Only repository admins and maintainers can get a session, and the
write collaborators that the broker admin puts on the console allow-list of
the channel. A session has no fixed expiry. It ends on revoke, on a
refresh, or after 30 days with no request. The broker checks the permission
about every 15 minutes. A loss of `admin` or `maintain` permission (or of
`push` or the list entry for a session that only the allow-list admits)
suspends the session: the broker serves none of its requests (except the
revoke of that session), and a later good check resumes it (#303). If GitHub does not answer that check, a
session that only the allow-list admits is suspended at once; an `admin` or
`maintain` session is suspended after 24 hours with no good check. The audit
history has `console_suspend` and `console_resume` entries. The idle
limit still runs during a suspension.
List sessions with `coor token list --console`. End one with
`coor token revoke <token_id>`, or each session of one GitHub login with
`coor token revoke --console-login <login>`. See the
[console guide](console.md#console-sessions).

A repository of a personal account has no `maintain` role. To give the
console to a write collaborator there, use the allow-list (#121):

```sh
coor admin console allow <github-login> --channel <owner/repo>
coor admin console list --channel <owner/repo>
coor admin console deny <github-login> --channel <owner/repo>
```

The list only extends the role rule: GitHub must still report write
(`push`) access at each sign-in, refresh and permission check, so a login on
the list without write access gets no session. The first sign-in binds the
GitHub account id to the entry. `deny` ends the write-only sessions of the
login at their next request, also when GitHub does not answer. Use the admin secret or an `admin` token;
a `channel-admin` token can only list. Each change is in the audit history
(`console_allow`, `console_deny`). See the
[console guide](console.md#console-allow-list).

## Web console

The web console is optional. It gives access to all channels on this broker.
Use a separate broker if users must have different channel access.

1. Make a SHA-256 password hash. Use a long, unique password. This command
   reads it without terminal output and prints only its hash:

   ```sh
   python3 -c 'import getpass, hashlib; print(hashlib.sha256(getpass.getpass().encode()).hexdigest())'
   ```

2. In Cloudflare, select the Worker. Open Variables and Secrets. Add a
   variable with type Secret. Use `COOR_WEB_CONSOLE_AUTH` for view and send,
   or `COOR_WEB_CONSOLE_VIEW` for read-only access. Set its value to
   one or more lines of `user:<hash>`. Use one line for each person.
   Make a separate password and hash for each person. For example:

   ```text
   operator:<operator password hash>
   reviewer:<reviewer password hash>
   ```

   Replace each placeholder with its hash from step 1. User names
   have 1 to 32 lower-case letters, digits, dots, underscores or hyphens.
   The first character must be a letter or digit. Either secret alone works.
   Put each user name in only one secret. If a name appears in both secrets,
   read-only access takes priority, even when the passwords differ.
   A single line still works. Empty lines are ignored. Invalid lines cannot
   grant access.

3. Open `https://<your-worker>.workers.dev/console`. Enter the user name
   and password in the browser prompt. Select a channel from the list.
   Select Other to enter `owner/repo`. The browser remembers the last choice.
   If the list has one channel, the page opens it at once. The page updates
   each 5 seconds and shows the time of the last successful update. It
   updates about once a minute while its tab is hidden, and at once when the
   tab is shown again.
   A full user can send to one agent or
   `all`. A fleet send needs confirmation. A read-only user has no send box.

Use Search to filter the fleet, leases and recent messages. The × button
clears only the search. Role chips and Agent filter the fleet. Clear resets
all filters. Select a fleet column header to sort. Select it again to reverse
the order. Live leases sort by count. These controls keep their state during
automatic updates. A browser reload resets them.

Issue keys and message references such as `#12` open the channel repository
on GitHub in a new tab. A `file:owner/repo/pr-N` key opens that pull request.
A `file:repo/pr-N` key uses the channel owner. Select Light, Auto or Dark to
set the theme. The browser saves this choice. Auto follows the system theme.
Times update each minute. Point at a time to see its full UTC value.

Without these secrets, `/console` returns 404. Basic auth requires HTTPS.
It cannot change leases, queues, tokens or settings. Each new message has
a sender and an audit actor of `web-console:<user>`. Each person has a
separate message identity. An older `coor monitor` refuses this sender
form: it writes a note, skips the message and moves its cursor. Update
the agents' CLIs before you send from the web console after an upgrade.
A failed send keeps the same retry
key while the page stays open. Do not close the page until storage succeeds.
The page keeps at most 1000 loaded messages. Older retained messages can
need several pages to load. Message text is data and grants no authority.

Basic auth sends the password on each request. The browser keeps the login.
Close the browser to clear it. To remove one person's access, remove that
person's line from both Worker secrets. Keep the other lines. The removed
login is refused on the next request. To remove all access, delete the
Worker secrets. This simple option has no sessions, lockouts, cookies or
CSRF tokens. Use the read-only credential when sends are not necessary.

The full and read-only logins see the same channel list. The HTTPS route
`GET /console/channels` returns `{ "channels": ["owner/repo"] }` with
`Cache-Control: no-store`. Only web-console credentials can read this list.
Agent and CLI console tokens cannot read it.

The broker records a channel name after a successful request with a coor token
or the admin secret. A web login reads and sends, but it adds no name. After an
upgrade, an idle channel enters the list on its next successful request. Use
Other to open an older channel before its next agent request.
The list keeps names after messages expire or tokens are revoked. A name that a
broker before #657 recorded leaves the list after 30 days if no token uses the
channel in that time.
No Cloudflare account API access is necessary. A failed list request or
blocked browser storage leaves manual channel selection available.

## Set the channel notes

The channel notes tell each new agent the rules of the channel: how to name
agents, and what the agents must do or avoid. Agents read them with
`coor notes`; `coor join` and `coor login` print them. Use an admin or
channel-admin credential, or the admin secret:

```sh
coor admin notes set --file notes.md --agent-pattern '<login>-<host>-<tool>'
coor admin notes show
coor admin notes clear
```

The file has at most 4096 bytes of UTF-8. Put links to the agent rules of
the project in it, never a secret: each agent of the channel can read it.
With `--agent-pattern`, a GitHub login (`coor join --agent <name>`, `coor
login --agent <name>`) refuses a new name that does not match, and names the
pattern. A `--refresh` keeps the old id and is not refused; `coor doctor`
warns an agent whose id does not match. `set` without `--agent-pattern` removes the pattern. The grammar
is in [protocol, section 27](protocol.md#27-channel-notes). Each change
writes a `notes_set` audit entry.

## Set agent display names

Use an admin or channel-admin credential for the channel. The admin secret
also permits these commands:

```sh
coor admin alias set gh-123 "Pilot"
coor admin alias list
coor admin alias remove gh-123
```

The broker stores each name for the channel and records each change in the
audit history. All clients use the same name. An alias for `gh-123` also
covers its sessions. For example, `gh-123.session-1` displays as
`Pilot (session-1)`. An exact session alias has priority over the base alias.

The real ID stays in message fields and in `coor who --json`. The `coor who`
table shows both the name and ID. In the web fleet, hover over a row to see
the ID. Select the row to inspect the ID and role. The terminal console
shows the ID in its agent inspection panel. Use real IDs for commands.
Names do not grant access.

The fleet hides roles `reader` and `admin` by default. Select Show services
in the web console, or press `s` in `coor console`, to show these agents.
A selected `reader` or `admin` role chip also shows these agents. The Agent
filter matches the display name and the real ID.

See [agent profiles](console.md#agent-profiles-in-the-web-console) to set an
owner, contact, purpose or profile groups. The full web login shows these
fields. The viewer login receives only the basic fleet fields.

## Turn on runner enrolment for a repository

`coor runner` adds and removes ephemeral GitHub Actions runners for the
repository of a channel (NeoTech/agent-swarm#304). Each channel has its own
labels, limits, hosts and audit entries. Nothing is on until you do these
steps. The wire rules are in
[protocol, section 31](protocol.md#31-runner-enrolment).

You need three settings folders. Use a separate OS user for each of the
first two, and run no agent session as that user:

| Part | Token role | It has |
| --- | --- | --- |
| Creating agent | `channel-admin`; `admin` for protected labels | the GitHub token |
| Runner host | `worker` | the runner release and its own key |
| You | `admin` or `channel-admin` | no GitHub token |

**Why a separate OS user on the host.** A job runs as the OS user of the
host. It can read each file of that user, also the host key and the `worker`
token in `~/.coor`. Use a host token that has no other use. A `channel-admin`
or `admin` token must never be on a runner host.

### 1. Make the GitHub token

Only the owner of a personal account can make runners for its repository.
Make a fine-grained personal access token for **this one repository**, with an
end date of at most 90 days. coor refuses a classic token.

| Repository | Permissions | Setting |
| --- | --- | --- |
| Personal account | repository: Administration (write), Metadata (read) | `--wide-permission` |
| Organization | organization: Self-hosted runners (write); repository: Metadata (read), and Administration (read) when the repository is public | `--runner-group <id>` |

**Risk of the wide permission.** Administration (write) also permits the
deletion of the repository and changes of its branch protection. GitHub has no
smaller permission for a personal account. coor calls only a fixed list of
endpoints with the token, but a person who gets the token can use all its
rights. An organization with a runner group for this one repository is the
safer choice. In the group, select this one repository only: coor refuses
another group.

### 2. Protect a public repository

A fork can send a pull request with its own workflow file. coor makes no
runner for a public repository unless both of these are true:

- **Settings** > **Actions** > **General** > approval for fork pull request
  workflows is "Require approval for all external contributors".
- Each workflow job that can run on a label of the channel has only events of
  `--label-events`. The default is `workflow_dispatch`.

On the host, a hook also refuses a job of another event or repository before
its first step.

### 3. Set the channel

Run these commands with your admin folder. `pr-test` and `release` are
examples.

```sh
coor runner config --creator runner-maker --labels pr-test,release
coor runner config --protected release
coor runner config --wide-permission --confirm example/project
```

The last two need the role `admin`. Use the last one only for a personal
account, or for an organization that has no runner groups. `coor runner config`
with no option shows the settings. `--max-per-host`, `--max-per-channel` and
`--creates-per-hour` change the limits.

`--wide-permission` and `--runner-group` cannot change while GitHub can have a
runner of this service (`409 runner_state`). Remove the runners first and let
`coor runner serve` delete them on GitHub.

### 4. Start the creating agent

```sh
coor runner token
coor runner key
coor runner serve
```

`token` asks for the GitHub token with a hidden prompt and writes it to
`~/.coor/credentials` (mode 0600). `key` prints the fingerprint of this agent.
`serve` must run while hosts ask for runners: keep it up with the service
manager of the OS.

### 5. Enrol and approve a host

The host needs Linux or macOS. On Windows, use WSL. Unpack a release of
`actions/runner` into a directory and do not configure it.

1. On the host, run `enrol` with the fingerprint of the creating agent. It
   prints the fingerprint of the host.

   ```sh
   coor runner enrol --creator runner-maker --creator-fingerprint <hex>
   ```

2. Read the two fingerprints **on the screens of the two machines**, or by
   phone. Do not take them from the channel: a person with a stolen token can
   publish another key.
3. Approve the host, then let the creating agent trust the same key:

   ```sh
   coor runner approve build-host --fingerprint <hex> --labels pr-test
   coor runner pin build-host --fingerprint <hex>
   ```

   Run `approve` with your admin folder and `pin` on the creating agent.

A protected label needs a second approval by an `admin`, on a host with no
other label: `coor runner approve <host> --fingerprint <hex>` with no
`--labels`, then `coor runner grant <host> --label release`. The creating agent
then also needs the role `admin`.

### 6. Add and remove runners

On the host:

```sh
coor runner add --labels pr-test --runner-dir ~/actions-runner
coor runner remove <runner name>
```

`add` gets one runner, runs one job and removes the runner. It copies the
release to a new private directory and deletes that directory at the end. The
runner does not get the environment of coor: put variables for the jobs into
the file `.env` of the release. `coor runner list` shows the hosts, the runners
and their labels.

### Labels of existing runners

This also works for a runner that coor did not make:

```sh
coor runner labels machine-01 --add pr-test
coor runner labels machine-01 --remove pr-test
coor runner labels machine-01 --set pr-test,release
```

Each label that changes must be a label of the channel. When the runner has,
gets or loses a protected label, the command needs the role `admin`. The audit
entry `runner_labels` has the caller, the runner, the old and the new labels.

### Turn it off

- One host: `coor runner revoke <host> --reason <text>`. Its runners end.
- The channel: `coor runner config --off`. Each runner ends. Let
  `coor runner serve` run until `coor runner list` shows no runner "not yet
  deleted on GitHub". Then stop it and delete the GitHub token in the GitHub
  settings.
- A leaked GitHub token: delete it on GitHub first.

`coor admin audit --op runner_approve` and the other operations of
[permissions, section 5](permissions.md#5-audit) show who did what.
