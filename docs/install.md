# Install the broker in your Cloudflare account

## First setup: three steps

A person who connects a new host to a team runs three commands:

```sh
curl -fsSL https://raw.githubusercontent.com/NeoTech/agent-swarm/main/scripts/install.sh | sh
coor join --interactive
coor agent new <name> --interactive
```

1. `install.sh` installs the CLI (see
   [Connect to an existing broker](#connect-to-an-existing-broker)).
2. `coor join --interactive` asks for the repository and the other values
   that no flag gives. It shows the tools on `PATH`, the version of `coor`
   against the broker, the settings folder and the host label. Then it
   shows a summary and asks to confirm. It signs in with GitHub, saves the
   settings and runs `coor doctor` and `coor preflight`. At the end it
   offers step 3. See [the --interactive convention](interactive.md).
3. `coor agent new <name> --interactive` makes the first agent (see
   [coor agent new](agent.md#coor-agent-new)).

The rest of this page is for the owner of the broker.

`coor install` deploys the broker (a Cloudflare Worker with one Durable
Object for each channel) to your own Cloudflare account. It uses the
Cloudflare REST API. It does not use `wrangler`.

> **Status.** The command is tested against a local mock of the Cloudflare
> API only. No person or agent has run it against a real account. The first
> real deploy must check the assumptions in
> [`docs/decisions/4-install.md`](decisions/4-install.md) (section 4.9).
> Use a test account for the first deploy.

## Connect to an existing broker

A collaborator can install the CLI and connect from the project folder:

```sh
curl -fsSL https://raw.githubusercontent.com/NeoTech/agent-swarm/main/scripts/install.sh | sh
coor join example/repo
```

The script runs with POSIX `sh` on Linux and macOS. It installs the CLI to
`~/.local/bin/coor`. Add `~/.local/bin` to `PATH` if necessary.
It downloads the latest release and checks its SHA-256 checksum. If `gh`
is present, its attestation check for this release tag must also pass. An API or download error
stops the script. A failed checksum or attestation also stops the script.

If GitHub reports that no release exists, the script builds `main` with
Cargo. This needs Rust 1.89 or later and git. The build uses a temporary
checkout with the skill file and the lockfile. It needs no Node.js or
Cloudflare credential. To select a release or a destination, download the
script and run `sh install.sh v0.1.0 /path/to/coor`.

The repository owner adds `.coor.toml` to the default branch:

```toml
worker_url = "https://broker.example.workers.dev"
```

An optional `channel = "example/shared"` selects a different channel.
The default channel is the repository argument. The URL must use HTTPS.
The owner must [enable GitHub sign-in](login.md#enable-login-for-a-channel)
on that channel. Public repository access alone gives no channel access:
an account with read access only records an access request, and an admin
approves it with `coor admin access approve <login> --role reader` (#336).

`coor join` reads
`https://raw.githubusercontent.com/<owner>/<repo>/HEAD/.coor.toml`.
It sends no credential to this address. A repository name with a token form
is refused (exit code 2) before any request. A missing file, a file without
`worker_url`, an invalid file and a file that `coor join` cannot read give a
one-line error. The error names `--worker-url` and links to the
[owner checklist](#owner-checklist). A missing or invalid file, or a file
without `worker_url`, gives exit code 2. A failed read gives exit code 1.
GitHub gives the same 404 for a missing file, a private repository and a
wrong repository name. To use a different broker, pass the address
directly:

```sh
coor join example/repo --worker-url https://broker.example.workers.dev
```

This option skips discovery and uses the repository argument as the channel.
`coor join` signs in with the empty GitHub scope. For a private repository,
use the manual setup with `coor login --private-repo` (see
[private repositories](login.md#private-repositories)).
`join` accepts these additional options:

| Option | Function |
| --- | --- |
| `--agent <name>` | Requests an agent name suffix, as in `coor login`. |
| `--role reader\|sender\|worker` | Requests a role limit, as in `coor login`. |
| `--home <dir>` | Selects the settings folder. The default is `~/.coor`. |
| `--host-label <label>` | Sets `[host] label` in `config.toml` (1 to 32 of `a-z`, `0-9` and `-`). |
| `--keep-token` | Keeps the stored token of matching settings. No sign-in. |
| `--force` | Replaces different settings and a different installed skill. |
| `--interactive` | Asks for each value that no flag gives and confirms before a write. See [the --interactive convention](interactive.md). |

Before the user code, the command shows the broker address and the client ID
of the GitHub app. If one of them is not the one that you expect, stop. Then
open the GitHub page that the command shows and enter the user code.
After approval, `join` writes `worker_url`, `channel`, and the assigned
`agent_id` to `config.toml`. It keeps an existing matching settings file.
A different settings file needs `--force`. A settings file without
`agent_id` also needs `--force`, and join refuses it before sign-in. If the
folder has credentials but names no broker for them, join needs the address
from you (`--worker-url`): it does not use the address of `.coor.toml` for them. The channel credential goes
only into the private credentials file. Run `coor join` from the project
folder. The command installs the skill at `.claude/skills/coor/SKILL.md`
in the current folder, as `coor skill install` does. The `--home` option
selects only the settings folder. It does not change the skill folder.

The command then runs the `coor doctor` checks. On success it prints:

```text
Connected to example/repo as gh-123 (worker). Agents: run coor monitor.
```

After this output, stderr gets one line for each check that needs no
person: `tools:` (the programs `claude`, `codex`, `tmux`, `git` and `gh` on
`PATH`), `version:` (the version of `coor` against the broker, with the
`coor self-update --to <tag>` line for an older `coor`), `host label:`,
`preflight:` and `next: coor agent new <name> --mode wrap|headless`. These
lines never change the exit code, and stdout does not change.

The checks of a join start no agent tool. `tools:` only looks for the files on
`PATH`. `preflight:` is the host part of `coor preflight` only: free disk
space, load, free memory and swap, with the limits of `[preflight]` in
`config.toml`, as one `READY` or `WAIT` line (it runs host utilities such as
`df`, and on macOS `vm_stat` and `sysctl`, on `PATH`). It runs no usage command (for
example `claude -p /usage`), no `--version` of a configured binary and no
`gh auth status`. It sends no status to the broker and writes no file. The
line names the full check: `coor preflight --tool <tool>`.

`--host-label` is checked before the sign-in: a `config.toml` whose `[host]`
table coor cannot edit stops the join before a token is issued. If the write
fails after the join, the line is `host label: not set: <reason>` and the
exit code does not change. `--keep-token` refuses a stored token that the
broker reports for a different agent than the `agent_id` of `config.toml`.
A `--home` (for any command that takes `--home`, or `COOR_HOME`) or an
answer that starts with `~/` is in your home folder, also when the shell
did not expand it. Other `~` forms such as `~bob/x` are refused.

An access request that waits for an admin is exit code 1. The error says
which command the admin runs. After the approval, run the same command
again.

A failed check returns an error. Settings, credentials, or the skill can
already be saved when a later step fails. Correct the reported problem
and run `coor join` again. Use the same agent option for an agent suffix.
On Windows, build the CLI from source and run `coor join example/repo`.
The skill goes into `.claude\skills\coor\SKILL.md` in the current folder.

An earlier version installed the skill in the user home folder. If that
copy is no longer needed, remove `~/.claude/skills/coor/` (on Windows,
`%USERPROFILE%\.claude\skills\coor\`). The command does not remove it.

## Owner checklist

This section is for the owner of a repository. Do these steps one time.
Then a collaborator can connect with `coor join <owner/repo>` and needs no
other information.

1. Get a broker. Deploy one with `coor install` (the steps below), or get
   the HTTPS URL of an existing broker from its owner.
2. Add `.coor.toml` to the default branch of the repository:

   ```toml
   worker_url = "https://broker.example.workers.dev"
   ```

   Add `channel = "<owner>/<name>"` only if the channel is not the
   repository name.
3. [Enable GitHub sign-in](login.md#enable-login-for-a-channel) on that
   channel. Without it, `coor join` cannot get a channel token.
4. Tell collaborators the repository name. For a private repository,
   `coor join` cannot read `.coor.toml` and cannot sign in. Give
   collaborators the broker URL. They run
   `coor login --channel <owner/repo> --private-repo --worker-url <https-url>`
   (see [private repositories](login.md#private-repositories)).
5. For a public repository, test it. Run `coor join <owner/repo>` from a
   clone of the repository. The command prints `Connected to ...`.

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

## Steps 1 and 2: set up the deploy credential

Follow the [Cloudflare admin guide](admin-guide.md#set-up-cloudflare) to create a bootstrap
token and run `coor admin cloudflare init`. Use the same settings folder
for the admin commands and `coor install`.

An existing deploy entry with `name`, `account_id` and `api_token` still
works with `coor install`.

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
| The file mode gives other users access | On Unix, run `chmod 600 ~/.coor/cloudflare.json`. |
| The Windows ACL gives other users access | Run `coor doctor --fix-permissions`. See [Windows credential files](admin-guide.md#windows-credential-files). |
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

## Windows

The default settings folder is `%USERPROFILE%\.coor`. In Command Prompt,
run `icacls "%USERPROFILE%\.coor"` to check the folder. Run `icacls`
with the path to `cloudflare.json` to check the file.

Run `coor doctor --fix-permissions` after you make `cloudflare.json`.
The installer creates `credentials-admin` with a protected owner-only
access control list. See [Windows credential files](admin-guide.md#windows-credential-files)
for the repair steps and the `icacls` command for inherited access.
