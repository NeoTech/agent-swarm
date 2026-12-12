# Operator runbook

Use this page for daily broker administration. Use a separate settings
folder for each broker. Examples use `example/repo` and a placeholder URL.
Replace them with your channel and broker URL. Never put a secret in a
command argument, message, issue or log.

## Credentials and recovery copies

Keep a protected copy of each credential in a password manager. Record its
account, purpose and expiry. Check access to recovery copies before changes.
Local credential files must have owner-only access (0600 on Unix).
See [Windows access checks](admin-guide.md#windows-credential-files).

| Credential | Location and use |
| --- | --- |
| Broker admin secret | Worker secret `COOR_ADMIN_SECRET`; local `~/.coor/credentials-admin` from install. Admin commands read `admin_secret` from the selected folder's `credentials` file. See [admin setup](admin-guide.md#install-the-broker). |
| Cloudflare deploy token | `~/.coor/cloudflare.json`. The generated token expires after 90 days. Keep the bootstrap token separate. Rotate before expiry. |
| GitHub OAuth app | GitHub OAuth Apps settings; Worker secrets `COOR_GITHUB_CLIENT_ID` and `COOR_GITHUB_CLIENT_SECRET`. Setup reads hidden prompts. |
| Metrics credential | A separate channel token with role `admin`, in a private credentials file. The broker admin secret cannot read metrics. |
| Web console logins | Worker secrets `COOR_WEB_CONSOLE_AUTH` and `COOR_WEB_CONSOLE_VIEW`. Keep passwords and hash lines private. |
| Agent credentials | Each agent's `~/.coor/credentials`. Use a separate token for each agent. |

These commands need a live Cloudflare account. They are not local checks:

```sh
coor admin cloudflare status --account broker
coor admin cloudflare rotate --account broker
coor admin login setup --account broker
```

Rotation needs a valid bootstrap credential. See
[Cloudflare rotation](admin-guide.md#cloudflare-tokens) and
[OAuth setup](admin-guide.md#store-the-app-settings-and-enable-a-channel).

## Health and version

This command needs a running broker. It needs no credential:

```sh
curl --fail https://broker.example.workers.dev/health
```

Check `ok`, `protocol`, `version`, `commit` and `deployed_at`.
Compare `version` with `coor --version`. Health checks the Worker, not
message delivery. Use the [message probe](runbook.md#probe-setup) to check
storage and replay. Local coverage: `worker/test/health.test.mjs`.

## Deploy and roll back

These commands need a live Cloudflare account and the saved deploy token.
Run them on the admin machine with the existing `credentials-admin` file.
Use the CLI from the selected release:

```sh
coor install --release vX.Y.Z
coor install --rollback
```

Check health and the message probe after each deploy or rollback.
Rollback activates the Worker version from before the last install. It can
restore an earlier admin secret. Keep its recovery copy. See
[rollback details](install.md#go-back-after-a-bad-deploy).

To try a change before a release, use a separate checkout of the required
`main` commit. Build both parts from that same commit, with full git history:

```sh
(cd worker && npm ci && npm run build)
cargo build --release --locked -p coor
target/release/coor --version
target/release/coor install --force
```

The last command needs a live account. The build commands run locally.
Development versions have the form `X.Y.Z-dev.N+commit`. A development
version sorts before `X.Y.Z`, so replacing that release needs `--force`.
Check the commit and bundle before use: this flag also overrides other
installer safety checks. Use a throwaway account for the first live trial.
Local deploy coverage uses mock APIs in `cli/tests/install*.rs`.

## Cut a release

Only the maintainer starts a release and pushes a tag. These steps need
live GitHub access. Deploy also needs a live Cloudflare account.

1. Check that CI passed on `main`.
2. Open a version PR. Update `cli/Cargo.toml`, `Cargo.lock`,
   `worker/package.json`, `worker/package-lock.json` and `CHANGELOG.md`.
   Use the same version in both manifests.
3. Get an independent review and merge the PR.
4. Tag the release commit as `vX.Y.Z` and push the tag. Follow the
   [release procedure](release.md#prepare-a-release).
5. Wait for the release workflow. It publishes the release. Check the
   assets, checksums and attestations of the published release.
6. Deploy with `coor install --release vX.Y.Z`. Check health and the probe.
7. Ask users to run `coor self-update`, then `coor doctor`. It installs
   the version that `/health` reports. Find stragglers with `coor who`.
   An admin or the maintainer web console can send the `update` order
   instead (see [Remote update order](#remote-update-order)).

### Remote update order

The `update` order of
[protocol section 4](protocol.md#the-update-order) brings agents to the
broker version with one message. It is on by default for each agent
(NeoTech/agent-swarm#287).

1. A machine owner who does not accept remote updates adds
   `remote_update = false` to `~/.coor/config.toml`, above the first
   `[table]` line. A host needs no other setting. The agent loop runs
   `coor update-order <seq>` at an idle point for each `update` command
   that `coor monitor` prints, and restarts itself and the monitor when
   the exit code is 0.
2. Deploy the release and check `/health` (steps 6 above). The broker
   must list `remote-update` in `features`.
3. Send the order from the full web console, or with an admin token as a
   `POST .../messages` body. `coor send` has no command form. The body is
   `{"kind":"command","command":{"cmd":"update","args":["all"]},"body":"UPDATE all","to":"all","nonce":"<new key>"}`.
   Use one agent ID in place of `all` to update one agent. A
   `coordinator` token or the holder of `coordinator:main` gets 403.
4. Read the answers under the order: `ACK UPDATE done: v<version>` or
   `ACK UPDATE refused: <reason>`. `remote update off` means the owner
   turned it off. Use `coor who` to find the agents that did not follow.

The update commands need live release or broker access. Local installer
coverage is in `scripts/release.test.mjs` and `scripts/install.test.mjs`.
Do not add workflow triggers as part of routine release work.

## Agent tokens and host retirement

Use the admin settings folder with its channel and credential. These
commands need a running broker. Tests use a local broker with fake secrets
in `cli/tests/token.rs`.

```sh
coor token list
coor token issue worker-2 --role worker --out ./worker-2.credentials --reason "new agent"
coor token revoke <token_id> --reason "credential replaced"
coor token revoke --agent worker-2 --reason "host retired"
```

The issue command writes the token only to the new private file. Transfer
it through a private path. Do not copy it into chat. Rotate before the
90-day expiry: issue a second token, replace the agent's credentials,
restart its monitor, then revoke the old token ID.
For host retirement, revoke all agent IDs on that host. Remove their private
files. Broker tokens do not revoke web console or GitHub access. Remove
those separately when necessary. See [token recovery](tokens.md).

## Web console users

These steps need a live Cloudflare account, except for the local hash
command. A full login has an **Admin help** control with copy buttons.
Web console credentials apply to every channel on this broker.

1. Ask the person to generate a long, unique password on their own machine.
   They run this command at a hidden prompt:

   ```sh
   python3 -c 'import getpass, hashlib; print(hashlib.sha256(getpass.getpass().encode()).hexdigest())'
   ```

2. The person sends only the hash line to the admin through a private path.
   The admin adds `user:<hash>` as a new line in a Worker secret. Keep the
   other users' lines.
3. Open Cloudflare → Workers & Pages → your worker → Settings → Variables
   and Secrets. Edit `COOR_WEB_CONSOLE_AUTH` for view and send, or
   `COOR_WEB_CONSOLE_VIEW` for read-only access. Select **Deploy**.
4. The person opens `https://broker.example.workers.dev/console` and enters
   their user name and password at the browser prompt.

User names have 1 to 32 lower-case letters, digits, dots, underscores or
hyphens. The first character must be a letter or digit. A name in both
secrets is read-only, even if its passwords differ. Each user's sends are
audited as `web-console:<user>`.

To remove a user, delete their line from both secrets and deploy. To rotate
a password, ask for a new hash, replace the old hash and deploy. The browser
can keep the old password; close it and sign in again.

The hash is unsalted SHA-256. A short password can be guessed from it.
Use a long generated password. Treat the hash line as sensitive. Keep a
protected copy in a password manager. Basic auth requires HTTPS and sends
the password on each request. There is no session or password lockout.
Local coverage: `worker/test/web_console_users.test.mjs` and
`worker/test/web_console_help.test.mjs`.

## Metrics

Issue a separate `admin` role token for each channel that you monitor:

```sh
coor token issue metrics-reader --role admin --out ./metrics.credentials --reason "channel metrics"
```

This needs a running broker. Keep the file private. This role has full
channel admin permission; it is not a metrics-only role. The broker admin
secret does not work on `/metrics`. There is no separate Worker metrics
secret. Read `GET /metrics?channel=example/repo` with the token in an
`Authorization: Bearer` header. The equivalent channel route is
`GET /v1/channels/example/repo/metrics`.

Use a monitoring client that reads the private file directly and redacts
headers. Never put the token in a URL or shell argument. The response is
JSON. It includes counters, gauges and timing summaries. Check request
errors, rate limits, open streams, message counts and lease activity.
The client read needs a running broker. Local route and permission coverage
is in `worker/test/metrics.test.mjs` and `worker/test/http_metrics.test.mjs`.

## Who can connect

- `coor login` needs live GitHub and broker access. The channel must enable
  GitHub sign-in. Repository permission and channel policy limit the role.
- `coor login --console`, then `coor console`, needs GitHub `admin` or
  `maintain` permission. Release binaries and default source builds include
  the console.
  The console session has no fixed expiry. It ends on revoke or after 30
  days with no request. A loss of GitHub permission, or no answer from
  GitHub, suspends it until a good check (#303). It cannot change tokens or
  leases.
- The web console uses its own Basic credentials. It does not check GitHub
  membership. A full user can view and send; a read-only user can only view.

See [sign-in](login.md), [console access](console.md), and
[role limits](permissions.md). Local login tests use mocked GitHub responses.

## Common failures

| Failure | Corrective action |
| --- | --- |
| Old `gh` has no `gh attestation` | Upgrade `gh`. The installer refuses a failed attestation check when `gh` is present. If `gh` is absent, it checks SHA-256 only and prints a note. Use checksum-only installation only after you accept the missing provenance check. |
| HTTP 503 just after deploy | An old Durable Object can remain active briefly. Wait about one minute, then check health and retry. If failure continues, inspect diagnostics and use the [outage steps](runbook.md). |
| Lease held by a dead host | Stop its monitor. Wait up to 15 minutes after its last heartbeat. An admin can release it sooner with a reason. |

Runner enrolment (`coor runner`, [setup](admin-guide.md#turn-on-runner-enrolment-for-a-repository)).
`coor runner list` shows the code of an ended runner:

| Code or sign | Corrective action |
| --- | --- |
| `no_creator` | `coor runner serve` does not run on the creating agent. Start it, then ask again. |
| `not_pinned`, `pin_mismatch` | Compare the fingerprint on the host with `coor runner key` there. Then run `coor runner pin` on the creating agent. If the key changed and nobody changed it, revoke the host and its token. |
| `fork_policy`, `workflow_trigger` | Correct the GitHub setting or the workflow ([step 2](admin-guide.md#2-protect-a-public-repository)). |
| `wide_permission`, `runner_group` | Correct the settings of the channel (steps 1 and 3). |
| `github_unauthorized`, `github_forbidden` | The GitHub token ended or has a wrong permission. Make a new one and run `coor runner token`. |
| `not_picked_up` | The host stopped before the pick-up. Run `coor runner add` again. |
| `runner_limit` with no live runner | The creating agent did not delete the old runners on GitHub yet. Look at the output of `coor runner serve`. |
| `runner_state` on `coor runner config` | `--wide-permission` and `--runner-group` cannot change while GitHub can have a runner. Run `coor runner remove` for each one, and let `coor runner serve` delete them on GitHub. |
| A backup was restored | The backup has no hosts, settings or runners of this service. Do steps 3 and 5 of the setup again. Delete old `coor-` runners on GitHub by hand. |

For an admin release on a running broker:

```sh
coor lease release 123 --reason "holder stopped"
```

Check the holder before release. Local coverage is in `cli/tests/lease.rs`.
See the [outage runbook](runbook.md) for message recovery and backups.
