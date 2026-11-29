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
4. Clone this repository with its history (not a shallow clone). The build
   reads the version from git.

`coor install` connects directly to `api.cloudflare.com` on port 443. It
does not use a proxy and does not read `HTTPS_PROXY`, `HTTP_PROXY` or
`ALL_PROXY`: the token must go to the Cloudflare API only. On a network
that permits outbound traffic only through a proxy, `coor install` cannot
connect. Run it from a network with direct access.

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

   If you made the JSON file in a different folder, move the JSON file to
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

On Windows the file is `%USERPROFILE%\.coor\cloudflare.json`. Windows has
no file modes, so these points are different there:

- Do not run `chmod`. Keep the folder in your user profile.
- The file permission check is not done. `coor install` prints one `note:`
  line on stderr in each run to say so.
- `coor install` writes `credentials-admin` with no file mode. The output
  line says `no file mode on Windows`.

## Step 3: build

```bash
cd worker && npm ci && npm run build && cd ..
cargo build --release -p coor
```

The Worker modules are then in `worker/dist`. The CLI is
`target/release/coor`.

The two builds get the same version text from git:
`<version>-dev.<N>+<commit>`, for example `0.1.0-dev.41+0a1b2c3`. `<N>` is
the number of commits after the last version tag. A tagged commit has the
version only (`0.1.0`). Look at it:

```bash
target/release/coor --version
```

Build the two parts from the same commit. `coor install` refuses a Worker
build with a different version.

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

1. It reads the Worker list of the account and the `workers.dev` subdomain
   of the account. If one of these reads fails, nothing is changed.
2. It makes a random admin secret and writes it to the private file.
3. It uploads the modules of `worker/dist` with the Durable Object binding
   `CHANNEL`. The first upload has the SQLite storage migration. The upload
   records the version and the time of the install.
4. It sets the admin secret as the Worker secret `COOR_ADMIN_SECRET`.
5. It enables the `workers.dev` route.
6. It prints the broker URL.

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

The answer shows what runs and since when. It has no secret:

```json
{"ok":true,"service":"coor","protocol":1,"version":"0.1.0-dev.41+0a1b2c3","commit":"0a1b2c3","deployed_at":"2026-11-29T12:34:56Z"}
```

`version` must be equal to the output of `coor --version`.

## Options

| Option | Function |
| --- | --- |
| `--account <name>` | Selects the entry of `cloudflare.json`. Not necessary when the file has one entry. |
| `--name <worker>` | The name of the Worker. The default is `coor-broker`. |
| `--bundle <folder>` | The folder with the built modules. The default is `worker/dist`. |
| `--dry-run` | Prints the API calls and makes no call. |
| `--force` | Deploys over a newer version, over a Worker that `coor` did not install, with a Worker build of a different version, or with a new admin secret for a deployed Worker. |
| `--rollback` | Activates the version that was active before the last install. |
| `--home <folder>` | The settings folder. The default is `~/.coor`. |

## Update the broker

Build again (step 3) and run `coor install` again.

- The stored messages and leases stay. An update has no migration.
- The admin secret stays. The command reads it from
  `~/.coor/credentials-admin`.
- The Worker records the `coor` version (`COOR_VERSION`), the time of the
  install (`COOR_DEPLOYED_AT`) and the ID of the version that was active
  before (`COOR_PREVIOUS_VERSION_ID`).
- `coor install` refuses to deploy an older version over a newer one. A
  later commit count is newer (`0.1.0-dev.41` after `0.1.0-dev.40`), and a
  release is newer than its `-dev` versions. Use `--force` only if you are
  sure.

Run an update from the machine that has `~/.coor/credentials-admin`. On a
machine without this file, `coor install` refuses the update of a deployed
Worker. A new admin secret would replace the secret of the live broker, and
the admin of the first install would lose access. You have two options:

- Copy `credentials-admin` from the machine of the first install (keep file
  mode 0600). This is the safe option.
- Use `--force`. `coor install` then makes a new admin secret. The old
  admin secret stops.

## Go back after a bad deploy

```bash
target/release/coor install --rollback
```

This activates the version that was active before the last install. It
uploads nothing. It works from each machine that has the credentials file.
A second `--rollback` goes one more install back.

The admin secret is a part of a Worker version. A rollback brings back the
admin secret that the earlier version had. This has an effect only if the
last install made a new admin secret (`coor install --force` on a machine
with no `credentials-admin`):

- The rollback prints a `warning:` line.
- The `credentials-admin` file with the newer secret does not agree with
  the broker then. The file of the first install agrees again.
- To set the newer secret again, run `coor install` from the machine that
  has that file.

After a rollback, `deployed_at` of `/health` is the install time of the
version that came back.

## Errors

| Message | What to do |
| --- | --- |
| `no Cloudflare credentials file` | Do step 2. |
| `has file mode 0644; other users can read the secret` | Run `chmod 600 ~/.coor/cloudflare.json`. (Not on Windows: the check is not done there.) |
| `is not valid JSON` | Correct the file. It must be a list of entries. |
| `has 2 entries; select one with --account <name>` | Add `--account <name>`. |
| `no index.js` | Do step 3, or give `--bundle <folder>`. |
| `has a subfolder with module files` | `coor install` uploads only the top folder. Build the Worker with step 3. |
| `the Worker build has the version ..., and this coor has the version ...` | Build the two parts from the same commit (step 3). |
| `connection failed` | Check the network. `coor install` needs direct access to `api.cloudflare.com`: it does not use a proxy. |
| `the Cloudflare API refused the call: HTTP 403, code 10000` | The token is wrong, or it has no permission for this account. Make a new token (step 1). |
| `the account has no workers.dev subdomain` | Open **Workers & Pages** in the dashboard one time. Then run the command again. The check is before the upload, so nothing was changed. |
| `is deployed, and this settings folder has no admin secret` | Copy `credentials-admin` from the machine of the first install, or use `--force` (see "Update the broker"). |
| `which is newer than this coor` | Install the newer `coor`. |

Exit code 0 is a completed install. Exit code 2 is a refused command or a
bad file. Exit code 1 is a failure of the API or the connection. After exit
code 1, run the command again: it continues with the same admin secret.

## Remove the token

When the install is complete, you can delete `~/.coor/cloudflare.json`. You
need it again for an update or a rollback. To stop the token, delete it in
the Cloudflare dashboard (**My Profile**, **API Tokens**).
