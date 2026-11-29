# 4: `coor install` through the Cloudflare REST API

Issue: #4. Research: NeoTech/agent-swarm#11, comment "Research 6/7". Related
rules: #19 (item 2, tokens and secrets), #20 (section 3, bad deploy), #23
(Worker version and rollback). The steps for a person are in
`docs/install.md`.

The agent took each choice below alone. The maintainer can overrule each
entry. **No real deploy was made.** Each test uses a local mock of the
Cloudflare API and a FAKE token. Section 4.9 lists what the first real
deploy must check.

## 4.1 The token comes from a file, never from the command line

- **Status**: proposed.
- **Chosen**: the Cloudflare API token is read only from
  `<settings folder>/cloudflare.json`: a JSON list of `{name, account_id,
  api_token}`. `--account <name>` selects one entry. With one entry, no
  option is necessary. `coor install` has no option that takes a token, and
  it refuses `--cf-token`, `--token` and `--api-token`.
- **Chosen**: the file is refused if other users can read it (file mode
  `& 0o077 != 0`). On Windows the check is not done, and a stderr line says
  so.
- **Chosen**: no error text shows a part of the file, the value of an
  option, or a plain word of the command line. The JSON parser error is
  dropped, because it can quote the file.
- **Why**: #19, item 2: a token is never on a command line (other programs
  can read `argv`, and a shell keeps a history). This replaces the form
  `coor install --cf-token <token>` of the issue text.
- **Deviation from the issue text**: issue #4 says "Do not store the
  Cloudflare token". This work reads the token from a file that the person
  writes (`cloudflare.json`, file mode 0600). #19, item 2 permits a private
  file and forbids the command line, and the two rules cannot both hold with
  no file. `coor` itself writes the token to no file, and `docs/install.md`
  tells the person to delete the file after the install.
- **Windows**: there are no file mode bits. The behaviour that exists is:
  the check is not done; one stderr `note:` line for each run says so; a
  message does not tell the person to run `chmod`; the line about the admin
  secret says "no file mode on Windows". A test for a system without file
  modes pins this (`a_system_without_file_modes_says_that_the_check_is_not_done`).
- **Dropped**: an environment variable for the token (a child process and a
  crash report can show it); a prompt on the terminal (agents and scripts
  cannot use it).

## 4.2 The token goes to Cloudflare or to a loopback address only

- **Status**: proposed.
- **Chosen**: the API address is `https://api.cloudflare.com/client/v4`.
  The environment variable `COOR_CF_API_URL` can replace it, only with
  `http://127.0.0.1:<port>`, `http://localhost:<port>` or
  `http://[::1]:<port>`. Each other value is refused before a call. The
  client follows no redirect and uses no proxy: it does not read
  `HTTPS_PROXY`, `HTTP_PROXY` or `ALL_PROXY`. A network that permits
  outbound traffic only through a proxy cannot run `coor install`
  (`docs/requirements.md`, "Proxy"; `docs/install.md` says so).
- **Why**: the tests need a mock address. A free override would let a bad
  environment send the token to a different host.
- **Dropped**: a `--api-url` option (the same risk, and visible in the help
  as a normal option).

## 4.3 The Worker modules come from `worker/dist`

- **Status**: proposed.
- **Chosen**: `coor install` reads each `*.js` file of `--bundle <folder>`
  (default `worker/dist`, the output of `npm run build`) and uploads each
  file as one ES module part. `index.js` is the main module. The build
  output is flat, and the modules import each other as `./<name>.js`. The
  test `worker/test/install_e2e.test.mjs` pins this.
- **Chosen**: only the top folder is a bundle. A subfolder that holds a
  `*.js` file at some level is refused before a call: the upload would not
  have that module, and Cloudflare would refuse the import later.
- **Why**: the build is plain `tsc` with no bundler, so the upload needs no
  new tool and no new dependency. The CLI does not start `npm`.
- **Dropped**: the modules embedded in the CLI binary (`include_str!`). The
  issue text asks for it, but a `cargo build` would then need Node.js and a
  built Worker. It belongs to the release build of #23: the release
  workflow builds the Worker first and embeds it.
- **Dropped**: a bundler (a new dependency that nothing needs now).

## 4.4 The upload

- **Status**: proposed.
- **Chosen**: one `PUT /accounts/{account_id}/workers/scripts/{name}` with a
  `multipart/form-data` body: the part `metadata` (JSON) and one part
  `application/javascript+module` for each module.
- **Chosen**: the metadata has `main_module`, `compatibility_date`
  (`2026-07-01`, the date of the Worker tests), the binding
  `durable_object_namespace` `CHANNEL` of the class `Channel`, and
  `keep_bindings: ["secret_text"]`, so an update keeps the secrets.
- **Chosen**: the migration `{"new_tag": "v1", "new_sqlite_classes":
  ["Channel"]}` is sent only when the script list shows no `migration_tag`
  for the Worker. A Worker with the tag `v1` gets no migration. A Worker
  with a different tag is refused, also with `--force`.
- **Chosen**: `COOR_DEV_AUTH` is never sent. A deployed broker has no local
  test identity.
- **Why**: Cloudflare applies a migration one time. A second upload with
  the same tag fails. The stored messages stay because an update has no
  migration.
- **Dropped**: the read of the tag through an undocumented route
  (`/workers/services/...`, which `wrangler` uses).

## 4.5 The admin secret

- **Status**: proposed.
- **Chosen**: 32 bytes from the random source of the operating system
  (`getrandom`), written as 64 hexadecimal digits. It is stored in two
  places only: the Worker secret `COOR_ADMIN_SECRET` and the file
  `<settings folder>/credentials-admin` (file mode 0600, the line
  `admin_secret = "<value>"`). It is never printed.
- **Chosen**: the file is written before the first call that changes the
  account. If a later call fails, the next run uses the same secret.
- **Chosen**: a second install reads the file and sets the same secret
  again. A file that is not valid is an error and is not replaced.
- **Chosen**: if the Worker is deployed and the file is not there, the
  install is refused before a change, unless `--force`. A new secret
  replaces the secret of a live broker, and the admin of the first install
  loses access. With `--force` a new secret is made, a stderr note says so,
  and the upload records the plain-text binding `COOR_ADMIN_SECRET_NEW`.
- **Chosen**: the file is made under a new random name and then linked to
  its name (`link(2)`, `CreateHardLinkW`). A link is made only if the name
  is free, so two installs at the same time cannot replace the file of each
  other. A file system with no hard links gets the file through
  `create_new`, which has the same rule.
- **Chosen**: the secret text for the secrets call comes from
  `Token::authorization`. If that form changes, the call stops with an
  error. An empty secret is never sent.
- **Chosen**: the secret is set with `PUT .../scripts/{name}/secrets` after
  the upload.
- **Why**: the name `COOR_ADMIN_SECRET`, the line `admin_secret = "..."`
  and the minimum length of 32 characters agree with the token work of #6
  (`docs/protocol.md`, section 13, in PR #34).
- **Known limit**: at the first install the Worker runs for a short time
  with no admin secret (between the upload and the secret call). The broker
  refuses each caller then. That is safe, but not complete.
  If the secret call fails, the next run records that version as the
  previous version. A rollback to it gives a broker that refuses each
  caller, until the next install.
- **Dropped**: the secret as a `secret_text` binding in the upload
  metadata. It makes one version and has no time with no secret. It was
  dropped because the secrets route is the documented way to set a secret,
  and the mock test can pin it separately. The maintainer can prefer it
  after the first real deploy.

## 4.6 The version record and the rollback

- **Status**: proposed.
- **Chosen**: each upload has these plain-text bindings: `COOR_VERSION`
  (the rolling version of the CLI, `docs/decisions/23-rolling-version.md`),
  `COOR_DEPLOYED_AT` (the UTC time of the install) and
  `COOR_PREVIOUS_VERSION_ID` (the ID of the version that was active before
  the upload; not there at the first install).
- **Chosen**: `coor install --rollback` reads the active version, reads its
  `COOR_PREVIOUS_VERSION_ID` and makes a deployment with 100 % for that
  version. It uploads nothing.
- **Chosen**: a Worker secret is a part of a version, so a rollback brings
  back the admin secret of the earlier version. If the active version has
  `COOR_ADMIN_SECRET_NEW` (its install made a new admin secret), the
  rollback prints a `warning:` line on stderr: the `credentials-admin` file
  with the newer secret does not agree with the broker, and a new `coor
  install` from the machine with that file sets its secret again.
- **Chosen**: before an upload, `coor install` reads `COOR_VERSION` of the
  active version. It refuses, unless `--force`: a deployed version that is
  newer than the CLI; a version text that is not a Semantic Versioning
  text; a Worker with the same name and no `COOR_VERSION` (`coor` did not
  install it).
- **Why**: #23 and #20 (section 3). The record is in the Worker, not in a
  local file, so each machine with the credentials file can do the
  rollback, and a lost settings folder loses nothing.
- **Known limits**: a second `--rollback` goes one more install back; it
  does not go forward. The rollback warning knows only a new admin secret
  that `coor install --force` made. It does not know a `credentials-admin`
  file that a person changed by hand: `coor` cannot read a Worker secret,
  and it has no hash function to record a fingerprint (no new dependency).
- **Dropped**: the previous version ID in a file of the settings folder (a
  different machine cannot do the rollback); the second item of the
  deployment list as the target (a secret change makes a deployment too,
  so the second item is not always the last install).

## 4.7 The dry run

- **Status**: proposed.
- **Chosen**: `--dry-run` reads the credentials file and the build folder,
  prints the method and the path of each call, and makes no call. It writes
  no file. A test compares the printed list with the calls that the mock
  got for a real update.

## 4.8 Other choices

- **Status**: proposed.
- `coor install` writes `worker_url` to a new `config.toml`. It does not
  change an existing file (the TOML dependency has no writer feature).
- A new error variant `CoorError::Cloudflare {status, code, message}`. The
  text of the API is scrubbed of the token before it is kept.
- No new dependency.
- The Cloudflare API token is not kept by `coor`. The person can delete the
  file after the install (`docs/install.md`).
- Not in this work: `--channel` (the channel is a setting of the clients,
  the broker makes a channel at its first use), the delete of a Worker.

- The order of the calls: each read comes before the first change (script
  list, active version, account subdomain; then upload, secret, route). A
  refused or failed read leaves the account and the settings folder as they
  were.
- An error line has at most 300 characters (`error::one_line`). A refusal
  puts the instruction before a long path, or has no path.

## 4.9 Assumptions about the Cloudflare API

- **Status**: proposed - verify on the first real deploy.

Each item is behind one function in `cli/src/install/cf_calls.rs` (or
`bundle.rs` for the metadata). If Cloudflare differs, only that function
and the mock change.

| # | Function | Assumption |
| --- | --- | --- |
| A1 | `find_script` | `GET /accounts/{id}/workers/scripts` gives all scripts in one answer. Each item has `id` (the script name) and, after a migration, `migration_tag`. |
| A2 | `active_version_id` | `GET .../scripts/{name}/deployments` gives `deployments`, newest first. The first item is active, and `versions[].version_id` names its version. |
| A3 | `version_vars` | `GET .../scripts/{name}/versions/{version_id}` gives `resources.bindings`. A plain-text binding is `{"type": "plain_text", "name", "text"}`. |
| A4 | `broker_url` | `GET /accounts/{id}/workers/subdomain` gives `subdomain`. The broker address is `https://<name>.<subdomain>.workers.dev`. The call is made before the upload. An account with no `workers.dev` subdomain gives a 4xx answer (not 401 or 403) or an answer with no label: the install then stops with "the account has no workers.dev subdomain" and changes nothing. |
| A5 | `activate_version` | `POST .../scripts/{name}/deployments` takes `{"strategy": "percentage", "versions": [{"version_id", "percentage": 100}], "annotations": {"workers/message"}}`. |
| A6 | `bundle::metadata`, `bundle::multipart` | The upload takes one part for each module, with the file name as the part name, and resolves `./<name>.js` imports between the parts. `keep_bindings: ["secret_text"]` keeps the secrets. The first upload takes the migration with no `old_tag`. |
| A7 | `put_secret` | `PUT .../scripts/{name}/secrets` with `{"name", "text", "type": "secret_text"}` makes a new version that keeps the other bindings (also `COOR_PREVIOUS_VERSION_ID`) and is active at once. |
| A8 | `enable_subdomain` | `POST .../scripts/{name}/subdomain` takes `{"enabled": true, "previews_enabled": false}`. |
| A9 | `docs/install.md` | The account permission "Workers Scripts: Edit" on one account is sufficient for each call above, also for the Durable Object binding and the migration. |
| A10 | `rollback` | Cloudflare permits a deployment of the recorded previous version. It can refuse a version from before a Durable Object migration. The recorded version is never from before the migration `v1`, because the first install records no previous version. |

Checks for the first real deploy, on a test account: `coor install`;
`curl <broker URL>/health`; a second `coor install` (the messages stay, no
migration error); `coor install --rollback`; then delete the Worker and the
token.
