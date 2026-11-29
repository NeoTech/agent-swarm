# Install the broker in your Cloudflare account

`coor install` deploys the broker (a Cloudflare Worker with one Durable
Object for each channel) to your own Cloudflare account. It uses the
Cloudflare REST API. It does not use `wrangler`.

> **Status.** The command is tested against a local mock of the Cloudflare
> API only. No person or agent has run it against a real account. The first
> real deploy must check the assumptions in
> [`docs/decisions/4-install.md`](decisions/4-install.md) (section 4.9).
> Use a test account for the first deploy.

## Safety rules

- The Cloudflare API token is in one file: `~/.coor/cloudflare.json`.
- Do not put the token on a command line. `coor install` has no option for
  a token.
- Do not put the token into an issue, a pull request, a chat or a log.
- `coor install` refuses the file if other users can read it.
- `coor install` never prints the token or the admin secret.

## Before you start

1. Get a Cloudflare account. The free Workers plan is sufficient.
2. Open the Cloudflare dashboard one time and open **Workers & Pages**.
   Cloudflare then gives the account a `workers.dev` subdomain.
3. Install Rust 1.89 or later and Node.js 22.13 or later.
4. Clone this repository.

## Step 1: make the API token

Make a token with the minimum scope, on one account only.

1. In the Cloudflare dashboard, open **My Profile**, then **API Tokens**.
2. Select **Create Token**, then **Create Custom Token**.
3. Add the account permission **Workers Scripts: Edit**.
4. If the dashboard shows a permission for **Durable Objects**, add it.
5. Under **Account Resources**, select **Include**, then the one account
   that gets the broker. Do not select **All accounts**.
6. Add no zone permission and no other account permission.
7. Create the token. Save it to a file, for example `~/cf-token.txt`. Do not
   paste it into a terminal command.

If a different person makes the token for you, ask for exactly this scope:
Workers Scripts edit (and Durable Objects, if the dashboard shows it), on
one account.

## Step 2: write the credentials file

1. Find the account ID. It is on the **Workers & Pages** overview page. It
   has 32 hexadecimal digits. It is not a secret.
2. Make the settings folder:

   ```bash
   mkdir -p ~/.coor && chmod 700 ~/.coor
   ```

3. Make the file `~/.coor/cloudflare.json` in a text editor. Give it this
   content, with your account ID and your token:

   ```json
   [
     {
       "name": "test",
       "account_id": "<32 hexadecimal digits>",
       "api_token": "<the token>"
     }
   ]
   ```

   If you made the JSON file in a different folder, move your token file to
   `~/.coor/cloudflare.json`:

   ```bash
   mv <your file> ~/.coor/cloudflare.json
   ```

4. Make the file private:

   ```bash
   chmod 600 ~/.coor/cloudflare.json
   ```

5. Delete each other copy of the token (for example `~/cf-token.txt`).

The file is a list. It can have one entry for each account. `name` is your
own name for the entry (letters, digits, `.`, `_`, `-`).

On Windows the file is `%USERPROFILE%\.coor\cloudflare.json`. The file
permission check is not done on Windows, and `coor install` says so. Keep
the folder in your user profile.

## Step 3: build

```bash
cd worker && npm ci && npm run build && cd ..
cargo build --release -p coor
```

The Worker modules are then in `worker/dist`. The CLI is
`target/release/coor`.

## Step 4: look at the calls (dry run)

```bash
target/release/coor install --dry-run
```

This prints each API call (the method and the path). It makes no call. It
shows no header and no token.

## Step 5: deploy

Run the command from the root of the repository:

```bash
target/release/coor install
```

If the credentials file has more than one entry, select one:

```bash
target/release/coor install --account test
```

The command does these steps:

1. It reads the Worker list of the account.
2. It uploads the modules of `worker/dist` with the Durable Object binding
   `CHANNEL`. The first upload has the SQLite storage migration.
3. It makes a random admin secret and sets it as the Worker secret
   `COOR_ADMIN_SECRET`.
4. It enables the `workers.dev` route.
5. It prints the broker URL.

Results:

- `broker URL: https://coor-broker.<your subdomain>.workers.dev`
- The admin secret is in `~/.coor/credentials-admin` (file mode 0600). It is
  not printed.
- If `~/.coor/config.toml` did not exist, it now has the `worker_url` line.
  Add the line `channel = "<owner>/<repo>"`.

Check the broker:

```bash
curl https://coor-broker.<your subdomain>.workers.dev/health
```

The answer is `{"ok":true,"service":"coor","protocol":1}`.

## Options

| Option | Function |
| --- | --- |
| `--account <name>` | Selects the entry of `cloudflare.json`. Not necessary when the file has one entry. |
| `--name <worker>` | The name of the Worker. The default is `coor-broker`. |
| `--bundle <folder>` | The folder with the built modules. The default is `worker/dist`. |
| `--dry-run` | Prints the API calls and makes no call. |
| `--force` | Deploys over a newer version, or over a Worker that `coor` did not install. |
| `--rollback` | Activates the version that was active before the last install. |
| `--home <folder>` | The settings folder. The default is `~/.coor`. |

## Update the broker

Build again (step 3) and run `coor install` again.

- The stored messages and leases stay. An update has no migration.
- The admin secret stays. The command reads it from
  `~/.coor/credentials-admin`.
- The Worker records the `coor` version (`COOR_VERSION`) and the ID of the
  version that was active before (`COOR_PREVIOUS_VERSION_ID`).
- `coor install` refuses to deploy an older version over a newer one. Use
  `--force` only if you are sure.

Run an update from the machine that has `~/.coor/credentials-admin`. On a
machine without this file, `coor install` makes a new admin secret, and the
old admin secret stops.

## Go back after a bad deploy

```bash
target/release/coor install --rollback
```

This activates the version that was active before the last install. It
uploads nothing. It works from each machine that has the credentials file.
A second `--rollback` goes one more install back.

## Errors

| Message | What to do |
| --- | --- |
| `no Cloudflare credentials file` | Do step 2. |
| `has file mode 0644; other users can read the secret` | Run `chmod 600 ~/.coor/cloudflare.json`. |
| `is not valid JSON` | Correct the file. It must be a list of entries. |
| `has 2 entries; select one with --account <name>` | Add `--account <name>`. |
| `no index.js` | Do step 3, or give `--bundle <folder>`. |
| `the Cloudflare API refused the call: HTTP 403, code 10000` | The token is wrong, or it has no permission for this account. Make a new token (step 1). |
| `the answer has no good workers.dev subdomain of the account` | Open **Workers & Pages** in the dashboard one time. Then run the command again. |
| `which is newer than this coor` | Install the newer `coor`. |

Exit code 0 is a completed install. Exit code 2 is a refused command or a
bad file. Exit code 1 is a failure of the API or the connection. After exit
code 1, run the command again: it continues with the same admin secret.

## Remove the token

When the install is complete, you can delete `~/.coor/cloudflare.json`. You
need it again for an update or a rollback. To stop the token, delete it in
the Cloudflare dashboard (**My Profile**, **API Tokens**).
