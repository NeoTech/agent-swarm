# Broker admin guide

Use the [install guide](install.md) to set up the Worker and keep the broker
admin secret. Use the [token guide](tokens.md) to issue and rotate agent
tokens. The [permissions model](permissions.md) gives the rules for each
role.

## Add a team

1. Choose the channel name. Use the repository name in the form
   `owner/repo`. The broker has one log, lease table and token table for
   each channel.
2. With the broker admin credentials, issue the first token for the team
   administrator. Give the repository explicitly. For example:

   ```bash
   coor token issue team-admin --channel example/project --role channel-admin --out ./team.credentials
   ```

3. On the team administrator's machine, set `worker_url` to the broker
   address and `channel` to `example/project` in `config.toml`. Transfer
   the new token file by a private path. Place it in the settings folder
   as `credentials`. On Unix, use file mode 0600. On Windows, see
   [Windows credential files](#windows-credential-files).
4. The team administrator can now issue agent tokens, list the tokens, or
   revoke them in that channel. For example:

   ```bash
   coor token issue team-worker --role worker --out ./worker.credentials
   coor token list
   coor token revoke --agent team-worker
   ```

5. Use `coor token revoke --all --confirm example/project` to revoke all
   tokens of this channel. This also revokes the team administrator's
   token. Use the broker admin secret to make a new token for the team.
   To rotate the team administrator's token before expiry, use the broker
   admin secret or an `admin` token for the channel.

The broker host can read all messages on the Worker. For full separation,
install a separate broker in the team's Cloudflare account. Set the team's
`worker_url` to that broker.

For GitHub App setup, see the [GitHub mirror decision](decisions/8-github-mirror.md).

## Set up Cloudflare

### Dashboard setup

1. Sign up for Cloudflare. During account setup, open **Workers & Pages**
   to set up the account's `workers.dev` subdomain. The Workers Free plan
   supports the broker and its SQLite Durable Objects. Copy the account
   ID from the **Workers & Pages** overview.
2. Open **My Profile**, then **API Tokens**, then **Create Token**. Use
   the **Create Additional Tokens** template. Keep the default
   **API Tokens Write** permission. Copy the bootstrap token into the
   credentials file in the next step.

### Create the deploy credential

1. On Unix, make a private settings folder.

   ```bash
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

4. Preview the API calls and create the deploy token.

   ```bash
   coor admin cloudflare init --account broker --dry-run
   coor admin cloudflare init --account broker
   ```

   The deploy token expires after 90 days. It has Workers Scripts Write
   on this account. Workers access includes the Durable Objects that the
   Worker implements. The CLI verifies the token and stores it in
   `cloudflare.json`.

If you omit `account_id`, the CLI uses account discovery. Run `init`
without `--account` to select the only visible account. If the token sees
more than one account, supply the exact Cloudflare account name with
`--account` or add the ID to the file. Use the ID if the bootstrap token
cannot list accounts. Use the local entry name for subsequent commands.

For the build and deploy steps, see [Install the broker](install.md#step-3-build).
Keep the Cloudflare credentials on the admin machine.

### Check, rotate and remove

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

Teardown deletes the Worker and its Durable Object data. For a Worker
with a custom name, set `--name` and give the same name to `--confirm`.

```bash
coor admin cloudflare teardown --account broker --confirm coor-broker --dry-run
coor admin cloudflare teardown --account broker --confirm coor-broker
```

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
