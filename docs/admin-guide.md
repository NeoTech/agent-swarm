# Set up Cloudflare for coor

## Dashboard setup

1. Sign up for Cloudflare. During account setup, open **Workers & Pages**
   to set up the account's `workers.dev` subdomain. The Workers Free plan
   supports the broker and its SQLite Durable Objects. Copy the account
   ID from the **Workers & Pages** overview.
2. Open **My Profile**, then **API Tokens**, then **Create Token**. Use
   the **Create Additional Tokens** template. Keep the default
   **API Tokens Write** permission. Copy the bootstrap token into the
   credentials file in the next step.

## Create the deploy credential

1. On Unix, make a private settings folder.

   ```bash
   mkdir -p ~/.coor && chmod 700 ~/.coor
   ```

2. Use a text editor to make `~/.coor/cloudflare.json`. On Windows, use
   `%USERPROFILE%\.coor\cloudflare.json` and keep the folder private.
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

## Check, rotate and remove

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
