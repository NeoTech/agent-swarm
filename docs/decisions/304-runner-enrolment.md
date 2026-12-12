# 304: runner enrolment service (design)

Status: decided and implemented. The maintainer answered the questions of
section 13.8 on 2026-12-06. The other parts are proposed by an agent
(Contributor Trust) and the maintainer can change them. Section 13.11 gives
the status, and section 13.12 where the code differs from the design. The
live tests L1 and L2 of stage 1 are not done: they need the GitHub token of
the owner.

**The primary design is section 13.** The maintainer chose it on #304
(2026-12-05T19:38:31Z): one agent with GitHub access makes a runner
secret, encrypts it on its own host, stores the cipher text on the broker,
and sends an unlock key over `coor` to the receiving agent. That agent
picks the cipher text up one time and decrypts it. Section 13.4 gives the
security conditions, and section 13.8 the decided questions.

**Option A** (sections 2 to 12, the GitHub App: the Worker holds the App
key and makes each runner config) is now the dropped alternative (13.9).
Its text stays because section 13 re-uses its audit rules, edge refusal,
job-started hook, settings and test style.

Source: issue #304 and the maintainer comment of 2026-12-05: "I still want
the enrolment service in agent-swarm for other projects down the line."
Related: #191 (runners as broker resources, closed),
[decision 96](96-remove-github-app.md) (the old GitHub App was removed),
the [threat model](19-threat-model.md) and
[permissions](../permissions.md).

## 1. Goal and scope

An admin approves a runner host one time. After that, the host adds and
removes its own ephemeral GitHub Actions runners with one command each.
No runner token, runner config, App key or installation token goes into a
channel message, a log line, an audit entry, GitHub text or an agent
session.

The service is generic. It works for each repository that a broker channel
serves. The code has no project name and no label name. Each channel keeps
its own settings, hosts, runners and audit lines.

Not in scope: a registration token for a requester (over `coor` or
otherwise), runners for accounts without write access, organization runner
groups that serve more than one repository, and autoscaling of machines.

## 2. Facts from the GitHub documentation

| Fact | Source |
| --- | --- |
| `POST /repos/{owner}/{repo}/actions/runners/generate-jitconfig` takes `name`, `runner_group_id`, `labels` and `work_folder`. It returns `runner` (with its `id`) and `encoded_jit_config`. The org form is `POST /orgs/{org}/actions/runners/generate-jitconfig`. | [REST: self-hosted runners][rest-runners] |
| The repository endpoints of self-hosted runners need the repository permission `Administration` (write) for a GitHub App. The organization endpoints need the organization permission `Self-hosted runners` (write). | [REST: self-hosted runners][rest-runners], [permissions for GitHub Apps][app-perms] |
| `Administration` (write) also permits repository deletion and branch protection changes. | [REST: delete a repository][rest-delete], [REST: branch protection][rest-protect] |
| `DELETE /repos/{owner}/{repo}/actions/runners/{runner_id}` removes a runner. `GET /repos/{owner}/{repo}/actions/runners` lists runners with `id`, `name`, `status`, `busy` and `labels`. Registration and remove tokens (`.../registration-token`, `.../remove-token`) expire after one hour. | [REST: self-hosted runners][rest-runners] |
| A just-in-time runner is ephemeral: it takes one job and GitHub then removes its registration. An ephemeral runner that does not connect for one day is removed. A normal runner is removed after 14 days offline. | [autoscaling: ephemeral and JIT runners][autoscale], [removing runners][remove] |
| GitHub recommends self-hosted runners only for private repositories, because a pull request from a fork can run code on the runner. | [security hardening: self-hosted runners][harden] |
| A public repository can require approval before a workflow run of an outside contributor starts. The policy is readable and settable with `.../actions/permissions/fork-pr-contributor-approval`. | [approving fork runs][fork-approve], [REST: Actions permissions][rest-perms] |
| A runner can run a script before each job (`ACTIONS_RUNNER_HOOK_JOB_STARTED`). A non-zero exit fails the job before its steps. | [scripts before or after a job][hooks] |
| Runner groups that limit a runner to selected repositories exist only for organizations and enterprises. A personal account has no runner groups and no `maintain` role. | [runner groups][groups], [personal account permissions][personal] |
| A GitHub App signs a JWT (RS256, at most 10 minutes) with its private key, then gets an installation token (one hour). The token request can narrow `repository_ids` and `permissions`. `GET /repos/{owner}/{repo}/installation` gives the installation of one repository. | [App JWT][jwt], [installation token][inst-token], [REST: apps][rest-apps] |
| GitHub gives the App private key as a PEM file. | [App private keys][app-keys] |
| `GET /repos/{owner}/{repo}/collaborators/{username}/permission` gives the permission of one account. | [REST: collaborators][rest-collab] |
| A Worker secret is encrypted and is not visible after it is set. Web Crypto in Workers has RSASSA-PKCS1-v1_5 and Ed25519. | [Workers secrets][cf-secrets], [Workers Web Crypto][cf-crypto] |

Network access to these pages was not available in the session that wrote
this record. The facts come from the documentation as known at that time.
Stage 1 (section 11) checks each row against the live pages and against a
throwaway repository before code depends on it. The rows that need the most
care: the exact App permission names, the fork approval endpoint, the default
labels of a JIT runner, the runner group plan limits, and the answer of a
delete of a busy runner.

## 3. Threat model

Use the rules of the [threat model](19-threat-model.md). This feature adds
new assets and new attackers.

| Asset | Where it lives | If it leaks |
| --- | --- | --- |
| App private key | Worker secret `COOR_RUNNER_APP_KEY` only | The holder acts as the App on each repository of each installation. For a personal-account repository that includes `Administration` (write): delete the repository, change branch protection. |
| Installation token (`ghs_...`) | Worker memory during one request | The same rights for one hour, narrowed to one repository. |
| JIT runner config | Worker memory, one HTTPS answer, CLI memory, runner process | The holder can start the runner and take the next job for the label, with its workflow secrets and `GITHUB_TOKEN`. |
| Host private key (Ed25519) | `~/.coor/runner/<channel>.key` of the runner OS user, mode 0600 | The holder can create and remove runners within the grants of that one host, until revoke. |
| GitHub OAuth token of the enrolling person | CLI memory and one HTTPS request, as in the device login (`docs/protocol.md`, section 17) | Not stored by the broker. |

Attackers and controls:

1. **A fork pull request on a public repository.** It changes a workflow to
   run on a self-hosted label. Controls: section 9 decision D2 (fork
   approval policy, workflow check, job-started hook, ephemeral runners).
2. **A channel message or an agent.** It asks a host or an admin to add a
   runner or to approve a host. Controls: channel messages are data
   (threat model, item 1). Only typed, signed HTTPS requests change runner
   state. The channel never carries a runner request.
3. **A stolen host key.** Controls: grants are per host and per channel,
   with a label list and a count limit. Protected labels need a second
   grant. Revoke removes the host and deletes each of its runners. The
   broker re-checks the GitHub access of the host owner.
4. **A replayed or changed signed request.** Controls: the signature covers
   the method, the path, the channel, the time, a nonce and the body hash.
   The broker clock decides the time window. Nonces are single-use.
5. **A lost answer or a crash between GitHub and the broker.** Controls: a
   pending row before the GitHub call, and a reconcile step (section 8).
6. **A broker admin error.** Controls: a personal-account repository needs
   an explicit opt-in. Each change writes an audit line.
7. **Access to another repository.** An approval is a row in the channel
   object of one repository. An installation token is narrowed to the
   repository id of that channel. A host of channel A has no row in
   channel B.

Residual risks, stated plainly: a host OS user that also runs agent
sessions can read the host key and the runner process. Setup tells the
operator to use a separate OS user (section 6). The broker admin and the
Cloudflare account owner can read the Worker secret through a deploy.

## 4. Fit with the existing Worker

- **Credentials.** `readCredential` accepts a broker token, the dev
  identity, or the admin secret on token routes only
  (`worker/src/auth.ts:94-119`). The gate lets the admin secret do the
  `admin` action only (`worker/src/gate.ts:136-139`). The runner admin
  routes use the action `admin`. The host routes use a new credential kind
  `host` (a signature, not a Bearer token). `permits` gives no role access
  to the host routes (`worker/src/token_rules.ts:65-79`), the same way as
  the `bridge` route.
- **Roles.** No new token role. A host is not an agent: it cannot read,
  send or take a lease. This avoids a widening of `ROLES`
  (`worker/src/token_rules.ts:9-10`).
- **Per-channel settings.** The pattern is the `login_policy` table and its
  `GET`/`PUT .../login/config` route (`worker/src/login_desk.ts:23`,
  `worker/src/login_desk.ts:36-46`, `worker/src/index.ts:231-240`). The
  host list follows `console_allow`, which binds a GitHub account id to a
  login at first use (`worker/src/console_allow.ts:17`).
- **GitHub identity.** Enrolment re-uses `verifyGitHub`
  (`worker/src/github_login.ts:27`): the same OAuth app, the same exact
  repository check, no rename follow, no stored GitHub token.
- **Audit.** New operations go into `AUDIT_OPERATIONS` and
  `SECURITY_OPERATIONS` (`worker/src/audit.ts:24-52`). The caller writes
  the entry in the same storage transaction as the change, and logs the
  line after the commit (`worker/src/audit.ts:165-192`,
  `worker/src/login_desk.ts:48-56`). `scrubTokens` runs on each field.
- **Secret checks at the edge.** The broker refuses text in the token form
  (`worker/src/index.ts:46-52`) and revokes a leaked broker token
  (`worker/src/token_leaks.ts:78`). Stage 2 adds a refusal for the GitHub
  installation token form (`ghs_` and 36 characters) and for a PEM private
  key header in message text, lease keys and reasons.
- **Worker variables.** `Env` (`worker/src/index.ts:34-41`) gets
  `COOR_RUNNER_APP_ID` (not secret) and `COOR_RUNNER_APP_KEY` (secret,
  PKCS#8 PEM). Without both, the feature is off and `GET /health` does not
  list `runner-enrolment` (`worker/src/features.ts`).
- **Tests.** Miniflare `outboundService` gives a fake GitHub, as in
  `worker/test/login.test.mjs:42`.
- **CLI crypto.** `ring` 0.17 is already a dependency (`cli/Cargo.toml:26`).
  It makes and signs Ed25519 keys. No new crate is necessary.

## 5. Per-channel settings

The channel name is `<owner>/<repo>` (`docs/protocol.md`, section 2). Thus
the repository of the service is always the channel repository. No setting
can name a different repository.

| Setting | Default | Rule |
| --- | --- | --- |
| `runners` | `off` | `on` needs the checks of section 7.1. |
| `repository_id` | none | Set by the broker at `on` from `GET /repos/{owner}/{repo}`. A different id later (rename, transfer, new repository) stops the service until an admin sets `on` again. |
| `installation_id` | none | Set by the broker at `on` from `GET /repos/{owner}/{repo}/installation`. |
| `owner_kind` | none | `organization` or `user`, read from GitHub at `on`. |
| `wide_permission` | `false` | Must be `true` for `owner_kind: user`. Only the admin secret or an `admin` token sets it. The CLI prints the risk text and asks for the repository name again. |
| `labels` | empty | Allowed custom labels, 1 to 32 of `a-z 0-9 . _ -`, at most 64 characters each. A request with another label is refused. |
| `protected_labels` | empty | A subset of `labels`. A host needs a separate grant (D3). |
| `label_events` | `workflow_dispatch` | The events that a workflow which targets an allowed label can have (D2). `push` must be added on purpose. |
| `max_per_host` | 2 | Live runners of one host, 1 to 16. An approval can set a lower value. |
| `max_per_channel` | 8 | Live runners of the channel, 1 to 64. |
| `creates_per_hour` | 30 | Creates of one host in one rolling hour. |
| `runner_group_id` | 1 | Organization only: a group limited to this one repository. |

Route: `GET`/`PUT /v1/channels/<owner>/<repo>/runners/config`. `GET` needs
`admin`, `channel-admin` or the admin secret. `PUT` needs the same, except
`wide_permission`, `protected_labels` and `runners: on` for a user-owned
repository, which need `admin` or the admin secret. Each change that
changes a value writes one `runner_config` audit line with the old and new
values (no secret is a setting).

## 6. Keys and secrets

- **App key.** The admin creates the App (no webhook, no events, only the
  permission of D1 and `Metadata: read`). The admin converts the PEM key
  to PKCS#8 and stores it with the Cloudflare secrets API, as `coor
  install` stores the admin secret. The key never goes to disk on a host,
  into `~/.coor/credentials` of an agent, or into the repository. The admin
  deletes the downloaded file. Rotation: add a second key in GitHub, put the
  new secret, delete the old key in GitHub ([App private keys][app-keys]).
- **Installation token.** The Worker makes a new one for each operation,
  narrowed to `repository_ids: [<repository_id>]` and the one permission.
  It stays in memory for that request. It is never stored, logged, or put
  in an answer. The GitHub client module has a fixed allow-list of five
  endpoint forms (generate-jitconfig, list runners, get runner, delete
  runner, the reads of section 7.1). A test sends each other path and
  expects a refusal before `fetch`.
- **Host key.** `coor runner enrol` makes an Ed25519 key pair with `ring`.
  The private key goes to `~/.coor/runner/<channel>.key` (mode 0600; the
  Windows ACL of [decision 49](49-windows-credential-acls.md)). The broker
  stores only the public key and its SHA-256 fingerprint. The setup guide
  says: run the host under its own OS user. Agent sessions do not run as
  that user. A host that serves a protected label is a separate OS user from
  a host that runs pull request code (Camcraft already keeps
  `camcraft-pr-test` and `camcraft-cut` apart).
- **Signed request.** Header `Coor-Runner-Signature:
  host=<host id>, ts=<unix seconds>, nonce=<32 hex>, sig=<base64url>`. The
  signed text is `coor-runner-v1`, the method, the path with the channel
  key in lower case, `ts`, `nonce` and the hex SHA-256 of the body, each on
  its own line. This is a fixed profile in the spirit of RFC 9421. The
  broker refuses `ts` more than 300 s from its own clock and a nonce that it
  saw in the last 600 s (table `runner_nonces`, pruned on write).
- **JIT config.** The Worker gets it from GitHub and puts it only in the
  answer of the create request, with `Cache-Control: no-store`. It does not
  store it, log it or hash it into a message. The CLI keeps it in memory
  and starts the runner with it in the environment of the child process
  (stage 1 checks the runner input name; the fallback is a 0600 file that
  the CLI deletes when the runner starts). The CLI never prints it, also not
  with `--verbose`. A test reads the CLI output, the broker log and the
  audit history after a create and expects no part of the fake config.
- **Channel.** No runner request, config or key goes over the channel. The
  broker posts a short `runner` event only for approve and revoke (host
  name, labels, actor). Create and remove post nothing.

## 7. Flows

### 7.1 Turn the service on (admin)

1. The admin creates the App and installs it on the repository.
2. `coor runner config <owner>/<repo> --on --labels a,b [--protected c]`.
3. The broker makes an App JWT and reads the installation, the repository
   (`id`, `owner.type`, `private`) and, for a public repository, the fork
   approval policy.
4. The broker refuses `on` when: the App is not installed (409
   `runner_app_missing`); the owner is a user and `wide_permission` is not
   `true` (409 `runner_wide_permission`); the repository is public and the
   policy is not `all_external_contributors` (409 `runner_fork_policy`); a
   workflow check fails (D2, 409 `runner_workflows`).
5. The broker saves the settings and writes `runner_config`.

### 7.2 Enrol (host operator)

1. `coor runner enrol <owner>/<repo> --name <host>` runs as the runner OS
   user. It makes the key pair and runs the GitHub device login
   (`docs/protocol.md`, section 17) for the operator.
2. `POST .../runners/hosts` with the OAuth token in the Bearer header and
   `{name, public_key, os, arch}` in the body, signed with the new key
   (proof of possession).
3. The broker runs `verifyGitHub`. It requires `push`, `maintain` or
   `admin`. It stores the host as `pending` with the GitHub id and login of
   the operator. It shares the login rate limit (20 checks a minute).
4. The answer has the host id and the fingerprint. The operator gives the
   fingerprint to the admin out of band. `runner_enrol` audit line.
5. At most 16 pending hosts per channel. A pending host expires after 7
   days.

### 7.3 Approve and grant (admin)

1. `coor runner hosts` lists hosts with name, owner login, fingerprint and
   state.
2. `coor runner approve <host id> --fingerprint <hex> --labels a,b
   [--max 2] [--days 90]`. The fingerprint must match: this stops an
   approval of a different pending host with the same name. The labels must
   be in `labels` and not in `protected_labels`. The list is empty for a
   host that will get only protected labels (D3). The broker checks the
   owner again with `GET .../collaborators/{login}/permission` through the
   App. `runner_approve` audit line, `runner` event.
3. `coor runner grant <host id> --label c` adds one protected label (D3).
   `runner_grant` audit line.

### 7.4 Create (host)

1. `coor runner add [--label a]` signs `POST .../runners`.
2. The broker checks: the signature, the time and the nonce; the host is
   approved, not expired and not revoked; each label is granted; the
   counts and the hourly limit; the owner still has `push` (cached 15
   minutes, as the console check of `docs/permissions.md`, section 3); the
   service is `on` and `repository_id` is the same; the workflow check
   for the current default branch head (cached by commit SHA).
3. In one transaction it writes a `pending` runner row with a new name
   `coor-<host id 8>-<random 8>` and counts it.
4. It calls generate-jitconfig with that name, the labels and the group.
5. It sets the row to `live` with the runner id, and writes
   `runner_create`. A GitHub error sets the row to `failed` and the
   reconcile step deletes any runner with that name.
6. The answer has the runner id, the name and the config. The CLI starts
   the runner with the job-started hook of D2.

### 7.5 Remove (host)

`coor runner remove <name>` signs `DELETE .../runners/<runner id>`. The
broker refuses a runner of another host (403 `not_owner`) and a runner
that it did not create (404). It calls the GitHub delete. A busy runner
gets the state `removing` and the alarm tries again. `runner_remove` audit
line. An ephemeral runner that finished its job is gone on GitHub: the
broker marks it `gone` and writes `runner_gone` (no GitHub call needed).

### 7.6 Revoke (admin, or the host itself)

`coor runner revoke <host id> --reason <text>`. In one transaction the
broker sets the host to `revoked` and each live runner of it to
`removing`. After the commit it deletes them on GitHub; the alarm retries
the failures. Each signed request of the host then gets 401. A host can
also revoke itself (`coor runner unenrol`). `runner_revoke` audit line,
`runner` event. The kill switch of the channel also revokes each host.

## 8. Failure and recovery

| Case | Result |
| --- | --- |
| GitHub does not answer generate-jitconfig | 502 `github_unavailable`. The row is `failed`. Reconcile looks up the name and deletes an orphan. |
| The answer to the host is lost | The runner never connects. Reconcile deletes a `live` runner that is not online 15 minutes after create. GitHub also removes it after one day. |
| Delete of a busy runner fails | State `removing`. The alarm retries every 5 minutes. The job ends and the ephemeral runner goes away. |
| The App is uninstalled or the key is wrong | 409 `runner_app_missing` or 502. No new runners. Audit line `runner_error` once for each hour. |
| The repository is renamed, transferred or recreated | `repository_id` differs. The service stops until an admin sets `on` again. |
| The owner loses write access | The next create is refused, and the broker revokes the host with the reason `owner lost access`. |
| The broker clock and the host clock differ by more than 300 s | 401 `clock_skew` with the broker time. The CLI prints the difference. |
| A runner on GitHub with the prefix `coor-` and no row | Reconcile reports it in `coor runner list --all`. It never deletes a runner that it did not create. |
| Restore from a backup | Hosts and runners are in the backup. The nonce table is not. After a restore, reconcile runs at once. |
| The Worker secret is missing | The feature is off. Routes give 404 `feature_off`. |

Reconcile runs in the channel alarm at most every 5 minutes when the
channel has a row that is not `gone`. It makes one list call (100 runners a
page) and compares names and ids.

## 9. Audit lines

New `what` values. Each is a security operation (own table and cap,
`worker/src/audit.ts:43-52`).

| Operation | `what` | `target` |
| --- | --- | --- |
| Settings change | `runner_config` | `runner settings: <field> <old> -> <new>` |
| Enrol | `runner_enrol` | `host <id> <name> by github:<login> key <fingerprint 16>` |
| Approve | `runner_approve` | `host <id> <name>: labels <a,b> max <n> until <date>` |
| Protected grant | `runner_grant` | `host <id> <name>: protected label <c>` |
| Create | `runner_create` | `runner <runner id> <name> of host <id>: labels <a,b>` |
| Remove | `runner_remove` | `runner <runner id> <name> of host <id>` |
| Gone (finished) | `runner_gone` | `runner <runner id> <name> of host <id>` |
| Revoke | `runner_revoke` | `host <id> <name>: <n> runners removing` |
| Error | `runner_error` | `GitHub <operation>: <status>` |

`who` is `admin secret`, `<agent> (token <id>)` or `host <id> <name>`. No
line has a config, a token, a key or a full public key.

## 10. Test plan

Worker (Miniflare, fake GitHub through `outboundService`):

- JWT: the header, the claims and the time window; a real RS256 key of the
  test only; the installation token request is narrowed to one repository
  id and one permission.
- Endpoint allow-list: each other path is refused before `fetch`.
- Settings: each refusal of section 7.1; the opt-in; who can change what.
- Signature: good; wrong key; changed body, path, method or channel; old
  or future `ts`; repeated nonce; unknown, pending, expired and revoked
  host.
- Grants: an unapproved label, a protected label without a grant, a host of
  channel A in channel B, the count and hour limits.
- Create and remove: the pending row before the GitHub call; a lost answer;
  an error; remove of another host's runner; revoke removes each runner.
- No leak: after each flow, the log, the audit history, the channel log and
  each answer except the create answer hold no part of the fake config,
  the fake `ghs_` token or the key.
- Property test: random sequences of create, remove, revoke and GitHub
  errors never give more live rows than the limits, and never two rows with
  one name.
- Edge refusal of `ghs_` and PEM key text in messages.

CLI (Rust):

- Key file mode 0600 and the Windows ACL; the signed text matches a fixed
  vector shared with the Worker test (`schema/runner-signature.txt`).
- `add` with a fake broker: the config is in the child environment and in
  no output; the hook file is in place before the runner starts.
- The job-started hook refuses each event outside `label_events`.

Integration (`#[ignore]` or tag `integration`, on request only): one
throwaway repository and one throwaway App. Enrol, approve, add, run one
`workflow_dispatch` job, remove, revoke.

## 11. Staged implementation

Each stage is one draft PR with its tests. No source file passes 400 lines.

1. **Verify facts.** Check each row of section 2 against the live pages and
   a throwaway repository. Record the result in this file. No product code.
2. **Edge refusal.** Refuse `ghs_` tokens and PEM private keys in message
   text, lease keys and reasons (`index.ts`, `validate.ts`). Useful alone.
3. **GitHub App client.** `worker/src/runner_github.ts`: JWT, installation
   token, the endpoint allow-list. Tests with a fake GitHub. Not routed.
4. **Settings.** `runner_settings.ts`, the config route, the checks of
   7.1, `runner_config` audit, the feature flag.
5. **Hosts.** `runner_hosts.ts` and `runner_sign.ts`: enrol, approve,
   grant, revoke, nonce table, audit. CLI `coor runner enrol|hosts|
   approve|grant|revoke|unenrol`.
6. **Runners.** `runner_desk.ts`: create, remove, list, limits, pending
   rows, reconcile alarm, workflow check. CLI `coor runner add|remove|
   list`, the job-started hook.
7. **Backup and console.** The tables in the snapshot format, a console
   view of hosts and runners.
8. **Docs.** Admin guide "Turn on runner enrolment for a repository",
   protocol section, permissions table, runbook. The integration test.

## 12. Decisions for the maintainer (option A)

Option A is dropped (13.9). Section 13.7 shows which of these decisions
the chosen design settles, changes or keeps open.

### D1. App permission on a personal-account repository

Both repositories that use `coor` now (`NeoTech/agent-swarm`,
`NeoTech/Camcraft`) are public and are owned by a personal account. Thus
the only App permission that can create a runner is `Administration`
(write). That permission can also delete the repository and change branch
protection.

- **Recommended: A + B.** The code supports both kinds of owner. For an
  organization it uses only `Self-hosted runners` (write) and a runner
  group that holds only the one repository. For a user owner it refuses
  unless an `admin` sets `wide_permission: true` after a printed warning.
  The App has no other write permission, no webhook, and the Worker uses
  only the fixed endpoint list. For Camcraft the recommendation is to move
  the repository to an organization when that is convenient, and to use B
  until then.
- Why: the maintainer asked for both kinds of owner. B alone keeps a key
  in a Cloudflare secret that can delete the repository. A alone blocks
  all personal-account projects. The fixed endpoint list and the narrowed
  installation token keep the actual use of the wide permission small.
- Dropped: **A only** (a transfer changes the channel name, so the channel
  needs a backup and restore under the new name, and other projects can not
  use the service). **B with no opt-in** (a wide permission by default).
  **A registration token sent to the host** (out of scope in #304).
- Note: a runner group limited to selected repositories may need a paid
  organization plan. Stage 1 checks this. Without such a group, an
  organization runner can serve each repository of the organization that
  the default group allows.

### D2. Public repository and fork code

- **Recommended:** four controls, all required. (1) At `on` and at each
  create, the broker requires the fork approval policy
  `all_external_contributors`. (2) At `on` and at each create (cached by
  the default branch head SHA), the broker reads `.github/workflows` and
  refuses when a job that can run on an allowed label has a trigger
  outside `label_events` (default: `workflow_dispatch` only; `push` must be
  added on purpose). `pull_request_target`, `pull_request`, `issue_comment`
  and `workflow_run` are never allowed for these labels. (3) The CLI
  installs a job-started hook that fails a job whose event is outside
  `label_events` or whose repository is not the channel repository.
  (4) Runners are only ephemeral JIT runners.
- Why: a fork pull request can bring its own workflow file, so a check of
  the default branch alone is not enough. The approval policy stops the run
  before it starts. The hook stops it on the runner if an approval happens
  by mistake. Ephemeral runners stop one job from leaving state for the
  next one. The current Camcraft workflows already follow this rule
  (`pr-test.yml` and `cut.yml` use `workflow_dispatch` only).
- Dropped: **private repositories only** (both projects are public).
  **Policy check only** (one wrong approval runs fork code).
  **Hook only** (the hook runs on the host of the attacker's job, so it is
  the last control, not the only one). **No check** (the risk that GitHub documents).

### D3. Post-merge and cut runners (protected labels)

- **Recommended:** `protected_labels` is a channel setting. A host gets a
  protected label only through a separate `grant` command, by `admin` or
  the admin secret (not `channel-admin`). A host with a protected label
  cannot also hold an unprotected label: the broker refuses the mix. The
  grant ends with the approval (90 days by default).
- Why: a runner whose result gates a merge or builds a release must not
  share a host account with pull request code. A separate command makes
  the second approval visible in the audit history. The project has one
  maintainer, so a rule of two different people is not possible.
- Dropped: **two different approvers** (one maintainer). **The same
  approval for each label** (no second approval). **No protected
  runners in the service** (the main use, post-merge and cut, then stays
  manual).

### D4. Host credential (added by this design)

- **Recommended:** an Ed25519 key pair on the host and signed requests.
- Why: the private key never leaves the host, also not at enrolment. A
  signature covers the body, so a proxy log or a copied request gives no
  reusable secret. `ring` is already a dependency.
- Dropped: **a broker token with a new `runner-host` role** (simpler and
  it re-uses revoke, but the token goes over the wire once and in each
  request, and it adds a role to `permits`).

### D5. A new GitHub App after decision 96 (added by this design)

- **Recommended:** a new App for runners only, with its own secrets
  (`COOR_RUNNER_APP_ID`, `COOR_RUNNER_APP_KEY`), no webhook and no claim
  or queue use. Decision 96 stays true for claims and queues.
- Why: #304 requires an App. Decision 96 removed the App for claims. A
  separate App keeps its permission and its failures out of the queue and
  lease paths.
- Dropped: **re-use of the old App** (it is removed and had other
  permissions). **A personal access token** (decision 96 drops it; it acts
  as a person and cannot be narrowed to one repository).

### D6. Who approves (added by this design)

- **Recommended:** `admin`, `channel-admin` or the admin secret approve
  unprotected labels in their channel. Protected labels, `wide_permission`
  and `on` for a user-owned repository need `admin` or the admin secret.
- Why: another project gets a `channel-admin` token for its own channel
  (`docs/permissions.md`, section 2). It can run its own normal runners.
  The wide permission is a broker-level risk, so the broker admin decides.
- Dropped: **admin only** (each project then waits for the broker admin).

## 13. The chosen design: stored runner secret, unlock key over `coor`

### 13.1 Source

The maintainer answered on #304 (account NeoTech, 2026-12-05T19:38:31Z).
This is a recorded maintainer comment:

> The key stored would be the token for the runner - not the github app
> private key.
> The key distributed - is the hash unlock key, so a coor worker can ask
> the cloudflare server for a secret.
> It receives the secret - and can unfurl it with the distributed hash
> unlock key.
> Thus we have a zero trust mechanism where one agent with gitbubb access,
> creating a runner token, using coor to store that tokenon cloudflare
> receving a hash unlock - that it sends over the coor network to the
> worker. that picks it up.

What this settles:

- The stored secret is a **runner secret** that one agent makes for one
  runner. It is not the App private key and not a long-lived GitHub
  credential. The Worker holds no GitHub credential.
- The item that goes over `coor` is an **unlock key**. The receiving
  `coor` worker asks the broker for the stored secret and decrypts it with
  that key.
- The broker stores only cipher text. With condition C5 (13.4, required)
  it cannot read the secret: the unlock key goes only wrapped to the
  recipient. A clear unlock key is not a valid form (13.3).

This section is now the primary design. Option A (sections 2 to 12, the
GitHub App) is the dropped alternative (13.9). The parts of sections 3 to
11 that do not need the App (audit rules, edge refusal, test style, the
job-started hook, the per-channel settings) still apply where 13.4 and
13.5 say so.

Terms in this section:

| Term | Meaning |
| --- | --- |
| Creating agent | The one `coor` agent that has GitHub access. It makes the runner secret. Its agent id is the channel setting `runner_creator`. |
| Receiving agent | The `coor` agent on the runner host. It starts the runner. |
| Runner secret | The item from GitHub: a JIT config (recommended, 13.6) or a registration token. |
| Stored object | The cipher text of the runner secret in the channel Durable Object, under a random object id. |
| Unlock key | The random AES key `K` that decrypts the stored object. The broker never receives it in clear text when C5 applies. |
| Pick-up | One authenticated HTTPS request of the receiving agent that returns the cipher text one time. |

### 13.2 The flow, step by step

1. **Request (optional).** The receiving agent asks for a runner with a
   normal message, for example `need runner pr-test` to the creating agent.
   This is data, not an order (threat model, item 1). The creating agent
   decides.
2. **The creating agent makes the runner secret.** It calls GitHub with its
   own credential:
   `POST /repos/{owner}/{repo}/actions/runners/generate-jitconfig` with a
   name `coor-<recipient>-<random 8>`, the labels and the runner group
   (13.6). `runner_group_id` is a required field. A personal account has
   no runner groups, so a personal-account repository uses the default
   group `1` (not verified live, 13.10). For a registration token it calls
   `.../actions/runners/registration-token`.
   GitHub permission of that account (not verified live, 13.10): on a
   repository of a personal account, only the owner has `admin` access, so
   only a credential of the owner can make a runner secret. A collaborator
   cannot. A fine-grained
   personal access token needs the repository permission `Administration`
   (write); a classic token needs `repo`. On a repository of an
   organization, a repository admin can do it, and the organization
   endpoints need the organization permission `Self-hosted runners`
   (write).
3. **Reserve.** The CLI asks the broker for a new object:
   `POST /v1/channels/<owner>/<repo>/runner-secrets` with
   `{recipient, labels, ttl_seconds}`. The broker checks: the caller is the
   agent id of the channel setting `runner_creator` and has the role
   `admin` or `channel-admin` (13.7, D6); the recipient is a valid agent
   id with a live token in the channel, and not `all`, `broker` or a
   group; the labels are in the channel setting `labels`, and a protected
   label needs an `admin` caller (D3); the TTL is 60 to 3600 s (default
   900 s); at most 8 live objects for each recipient. It makes a random
   128-bit **object id** (not derived from `K` or the secret) and the
   expiry (broker clock), and answers with both.
4. **Client-side encryption and store.** The `coor` CLI of the creating
   agent makes a random 256-bit unlock key `K`
   (`ring::rand::SystemRandom`). It encrypts the runner secret with
   AES-256-GCM, a random 96-bit nonce and the associated data
   `coor-runner-secret-v1 | channel | object id | recipient | expiry | labels`.
   The associated data binds the cipher text to one channel, one object,
   one recipient and one expiry: a swapped or moved object does not
   decrypt. `K` and the clear text stay in the memory of the CLI. `ring`
   0.17 is already a dependency (`cli/Cargo.toml:26`) and has AES-GCM,
   HKDF and X25519. No new crate. The CLI sends
   `PUT .../runner-secrets/<object id>` with `{nonce, ciphertext}` (at
   most 16 KiB). The broker writes the cipher text and the audit line
   `runner_secret_store` in one transaction, and sets an alarm at the
   expiry.
5. **The unlock message.** The CLI sends one direct message: `to` is the
   recipient agent id, `kind` is a new typed kind `runner_secret`, and the
   body has a fixed form with the object id and `K` wrapped to the
   recipient (condition C5). The body never holds `K` in clear text, and
   the broker (C7) refuses a body with an unwrapped key. The broker refuses this kind when `to`
   is not exactly the recipient of the object, or when the object is gone.
   The CLI never prints `K` and never puts it in a log line.
6. **Pick-up.** `coor monitor` of the receiving agent sees the message.
   `coor runner start` (or the monitor hook) sends
   `POST .../runner-secrets/<object id>/pickup` with the agent's own broker
   token. The broker checks that the agent id of the token is the
   recipient of the object, that the object is not expired (broker clock,
   also when the alarm is late) and not already picked up. In one
   transaction it deletes the row and writes `runner_secret_pickup`. Then it
   answers with the cipher text and the associated data, with
   `Cache-Control: no-store`. A wrong agent gets 404 (no proof that the
   object exists) and the broker writes `runner_secret_refused`.
   A lost answer loses the secret: the row is already deleted. This is on
   purpose (single use, C3). The broker sends a short `runner_secret`
   event to the creating agent at pick-up and at expiry (object id prefix
   and outcome only). If the receiving agent got no answer, it asks again
   with a new step 1 message, and the creating agent makes a new runner
   secret. An unused JIT runner is removed by GitHub (step 9).
7. **Decrypt.** The receiving CLI decrypts with `K` and the associated
   data. It checks that the channel, the recipient (its own id) and the
   labels match, and that the `from` of the unlock message is the creating
   agent id that it pinned at setup. It refuses an unlock message from
   another agent, also from an `admin`. A failed tag check stops here, and the CLI reports it in
   the channel (without `K`).
8. **Runner registration.** For a JIT config, the CLI starts the runner
   with the config in the environment of the child process (section 6,
   "JIT config") and installs the job-started hook (D2 control 3). The
   runner takes one job, and GitHub then removes it. For a registration
   token, the CLI runs `config.sh --ephemeral` with the labels of the
   associated data, but GitHub does not enforce them (13.6).
9. **Deletion.** The stored object is deleted at pick-up (step 6). The
   alarm deletes an object that nobody picks up at the expiry, with the
   audit line `runner_secret_expire`. The creating agent can delete it
   earlier (`DELETE .../runner-secrets/<object id>`, audit line
   `runner_secret_cancel`). GitHub removes a JIT runner that never
   connects after one day; the creating agent can delete it earlier
   through `DELETE .../actions/runners/{runner_id}`.
10. **Removal of a live runner.** An ephemeral runner removes itself after
    one job. To stop it earlier, the creating agent (the only agent with
    GitHub access) deletes it on GitHub. The receiving agent can only stop
    its local process.

Audit lines (security operations, `worker/src/audit.ts:43-52`):

| Operation | `what` | `target` |
| --- | --- | --- |
| Store | `runner_secret_store` | `object <id 8> for <recipient>: labels <a,b> expires <time>` |
| Pick-up | `runner_secret_pickup` | `object <id 8> by <recipient>` |
| Wrong agent | `runner_secret_refused` | `object <id 8> asked by <agent>` |
| Expiry | `runner_secret_expire` | `object <id 8> for <recipient>, not picked up` |
| Cancel | `runner_secret_cancel` | `object <id 8> by <agent>` |

No line holds `K`, the cipher text, the runner secret or a full object id.

### 13.3 What "zero trust" gives, and where it stops

The design keeps the runner secret away from the broker. But the unlock
message also goes through the broker:

- The broker sends **each** message of a channel to **each** reader of
  the channel. The `to` field selects only what `coor monitor` prints. It
  is not access control (`docs/protocol.md`, section 3). Thus a direct
  message is not private.
- The broker keeps each message in its log, in its backups and in the
  console history.

Thus, if `K` went in clear text in the message, the broker would hold both
the cipher text (until pick-up) and `K` (in the log, for the retention
time). Then the broker would be a trusted party, not a zero-trust party,
and the message would hold a secret against the Prime Directive. This
clear-`K` mode is **dropped** (Q3, Q4): it is analysis only, and it is not
a valid form. `K` always goes wrapped to the recipient (C5), so the
message holds no secret at all and a passive read of the broker gives
nothing.

### 13.4 Security conditions

| Id | Condition | Where it sits | Status |
| --- | --- | --- | --- |
| C1 | The unlock message is a direct message to one agent id. The broker refuses `runner_secret` to `all`, a group, or an agent that is not the recipient of the object. | Broker, message edge | Required (Q4) |
| C2 | Pick-up is bound to the broker identity of the recipient: the agent id of the token must equal the stored recipient. | Broker, pick-up route | Required (Q4) |
| C3 | Single use and short TTL: the broker deletes the object in the pick-up transaction. TTL default 900 s, at most 3600 s (a registration token lives about one hour). The broker clock decides. | Broker | Required (Q4) |
| C4 | Audit: store, pick-up, refusal, expiry and cancel each write one line. | Broker | Required (Q4) |
| C5 | Wrap of `K` to the recipient: the receiving agent has an X25519 key pair (`~/.coor/runner/<channel>.key`, mode 0600) and publishes the public key to the broker. The creating CLI wraps `K` with X25519, HKDF-SHA256 and AES-256-GCM (a fixed profile in the spirit of RFC 9180) and puts only the wrapped key in the message. The creating CLI pins the fingerprint of each recipient key. The first pin and each key change are confirmed out of band (the host operator reads the fingerprint to the operator of the creating agent), never through the broker. | Both CLIs; the broker stores only the public key | Required (Q3, Q4) |
| C6 | Only a JIT config is stored, never a registration token (13.6). | Creating CLI | Required (Q2, Q4) |
| C7 | Edge refusal: the broker refuses message text with a registration token form, a `github_pat_`, `ghp_` or `ghs_` token, a PEM key or an encoded JIT config (section 11, stage 2). The broker checks the fixed form of a `runner_secret` body and refuses a body with an unwrapped key. | Broker, message edge | Edge forms done in stage 2 (13.11). The `runner_secret` body check comes with that kind. |

### 13.5 Security analysis

Each row gives what the attacker can do with the conditions C1 to C4 in
place. The middle column is analysis of the dropped clear-`K` mode only
(not a valid form, 13.3). The last column is the design: it adds C5 (wrap)
and C6 (JIT config only).

| Attacker | With C1 to C4 only (dropped mode, analysis) | With C5 and C6 too (the design) |
| --- | --- | --- |
| Channel reader (a `reader` token, the console, a copy of a backup) | Reads the object id, the recipient, the labels and `K`. It cannot pick up: the pick-up needs the token of the recipient (C2). After pick-up or expiry, `K` opens nothing (C3). | Reads only a wrapped key. Nothing. |
| Compromised broker, or a person who can deploy the Worker | Has the cipher text (until pick-up) and `K` (in the log): it can decrypt the runner secret. It can also give the cipher text to any caller and ignore C1 to C4. | Passive read (storage dump, log): nothing, as it never has the X25519 private key. Active attack: it gives the creating agent a false public key for the recipient and so gets `K`. Control: the key pin of C5, with the first pin and each change confirmed out of band. Residual: an operator who confirms a fingerprint without a real check. |
| Cloudflare insider (storage, backups) | The same as a compromised broker for stored data. | Nothing from stored data. |
| Stolen unlock key alone | Nothing without the token of the recipient (C2). A wrong agent gets 404 and an audit line (C4). | Nothing without the X25519 private key and the token of the recipient. |
| Stolen unlock key and the recipient's token | The runner secret, one time, before the TTL. The real recipient then gets 404 and reports it, so the theft is visible. | Also needs the X25519 private key: this is a compromised host. |
| Stolen token of the recipient alone | It can pick up, but it has no `K`. | It can publish its own public key for that agent id. Without an out-of-band check of the first pin or a key change, the creating agent then wraps `K` to the thief. Control: the out-of-band confirmation of C5. Then nothing. |
| Compromised receiving host | The runner secret of each object for that agent. With a registration token: any number of runners, persistent or ephemeral, with any labels, for about one hour. Thus it can take post-merge and cut jobs (D3) and keep a runner after the job (D2 control 4). | With a JIT config: one runner, with the labels and the group that the creating agent chose, for one job. It gets that job, its secrets and its `GITHUB_TOKEN`. It cannot add labels. |
| Compromised creating agent | It holds the GitHub credential of the owner: full control of the repository within that credential. The broker gives no control here. | The same. Run this agent under its own OS user, and give its credential the smallest scope (Q1). |

**The label problem (D3).** The broker cannot read the stored object, so
it cannot check the labels in it. With a registration token, the host
chooses the labels at `config.sh` time, and GitHub accepts each label (not
verified live, 13.10). Thus a registration token gives the host the choice
of labels, and no broker or creating-agent check can stop that. With a JIT
config, the creating agent sets the labels at `generate-jitconfig`, and
the host cannot change them (not verified; stage 1, 13.10). The controls then sit here:

- **Creating CLI:** it makes a JIT config only with labels from the channel
  setting `labels`. A protected label needs the caller role `admin` (D3,
  D6). It writes the labels into the associated data.
- **Broker:** it checks the declared labels of the store request against
  the channel settings and the caller role, and it writes the audit line.
  This is a check of a claim: the creating agent can call GitHub without
  the broker.
- **Receiving CLI:** after decrypt, it checks that the labels of the
  associated data match its own allow list.
- **GitHub:** on an organization, a runner group limited to the one
  repository. A personal account has no runner groups.

**Fork code on a public repository (D2).** The four controls stay. Their
place moves: (1) the fork approval policy `all_external_contributors` is a
GitHub setting, and the creating CLI reads it before each create and
refuses if it is different; (2) the workflow trigger check of D2 runs in
the creating CLI (it has GitHub access; the Worker has none now); (3) the
job-started hook runs on the receiving host; (4) ephemeral runners only:
a JIT config guarantees this, a registration token does not.

### 13.6 JIT config or registration token

| Property | JIT config (`generate-jitconfig`) | Registration token |
| --- | --- | --- |
| Labels | Fixed by the creating agent | Chosen by the host |
| Runner count | One runner | Any number in its lifetime |
| Lifetime | One job (ephemeral). GitHub removes a runner that does not connect after one day. How long an unused config stays valid is not verified live. | About one hour. A runner made with it can stay after that. |
| Ephemeral | Always | Only when the host gives `--ephemeral` |
| Runner group | Fixed by the creating agent | Default group (organization) |
| GitHub permission | The same as a registration token (not verified live) | `Administration` (write) on the repository |
| Size | A few KiB (not verified live) | Short |

**Recommended: store a JIT config, never a registration token.** The same
account that can make a registration token can make a JIT config (not
verified live), so the choice costs nothing. A JIT config keeps D2 control
(4) and D3 without a broker check. A stolen or misused JIT config gives one
job, not one hour of runners with any labels. Issue #304 also puts "a
registration token for a requester" out of scope. If stage 1 shows that
the creating account cannot make a JIT config, a registration token is
allowed only with a TTL of at most 900 s, a receiving CLI that always
gives `--ephemeral` and the labels of the associated data, and a creating
agent that lists the runners after the token expires (its creation time
plus about one hour, from the `expires_at` of the GitHub answer, not the
broker TTL) and deletes each runner with a label or a name that it did not
ask for. Until that list runs, a host can register runners after the
broker TTL ends.

### 13.7 D1 to D6 under this design

| Decision | Status now | Why |
| --- | --- | --- |
| D1 App permission | Settled: no App and no GitHub credential in the Worker. Open part: which credential the creating agent holds (Q1). | The maintainer chose an agent with GitHub access. The wide `Administration` permission now sits on the host of that agent, not in Cloudflare. |
| D2 Fork code | Kept. The four controls move to the creating CLI and the receiving host (13.5). Recommendation unchanged. | The fork risk does not depend on who makes the runner. |
| D3 Protected labels | Changed: the creating agent picks the labels; a protected label needs an `admin` caller at store. Safe only with a JIT config (Q2). | A registration token lets the host choose labels. |
| D4 Host credential | Settled: no Ed25519 enrolment key and no signed host requests. The pick-up uses the broker token of the recipient. Open part: the X25519 wrap key (Q3). | The flow of the maintainer uses the existing `coor` identity. |
| D5 New GitHub App | Settled: no App. Decision 96 stays true without exception. | The stored secret is the runner secret, not an App key. |
| D6 Who approves | Settled by the flow: the creating agent approves each runner when it stores the secret. Only the agent id of the channel setting `runner_creator` can store, with the role `admin` or `channel-admin`; a protected label needs `admin`. The receiving CLI pins that agent id. Recommended and taken here (Autonomous Work Law). | One agent with GitHub access decides. Another admin agent must not be able to send a self-made config. There is no host enrolment step. |

The goal of #304 "the maintainer approves a host one time" changes: the
creating agent approves each runner. It is an agent, so this can be
automatic: it answers the runner requests of step 1 by its own rules.

### 13.8 Questions for the maintainer: decided

The maintainer answered Q1 to Q4 on 2026-12-06 with "Accept all four
(Recommended)"
([the decision comment](https://github.com/NeoTech/agent-swarm/issues/304#issuecomment-7456069760)).

1. **Q1. Which GitHub credential does the creating agent hold?**
   Decided: the creating agent holds the owner's fine-grained GitHub token
   for one repository (`Administration` write, `Metadata` read, at most 90
   days), in `~/.coor/credentials` (mode 0600) under its own OS user.
   Recommended: a fine-grained personal access token of the repository
   owner, for one repository, with only `Administration` (write) and
   `Metadata` (read), an expiry of at most 90 days, stored only in
   `~/.coor/credentials` (mode 0600) of the creating agent under its own
   OS user. Why: on a personal-account repository only the owner can make
   runners, and a fine-grained token limits the wide permission to one
   repository. Dropped: a `gh` login or a classic token of the owner (all
   repositories, all scopes). Later: move the repository to an
   organization and use `Self-hosted runners` (write) only.
2. **Q2. JIT config only?** Decided: the broker stores a JIT config only.
   A registration token only if stage 1 proves that a JIT config is not
   possible. Recommended: yes (C6, 13.6). The fallback with
   a registration token applies only if stage 1 shows that a JIT config is
   not possible.
3. **Q3. Wrap the unlock key to the recipient (C5)?** Decided: the unlock
   key is wrapped to the receiving agent. Recommended: yes.
   Without it, the unlock key is a clear secret in the channel log, and the
   broker and Cloudflare can read the runner secret, so the design is not
   zero trust. With it, the broker stores only cipher text and wrapped
   keys. Cost: one X25519 key pair for each receiving agent and a key pin
   in the creating CLI.
4. **Q4. Confirm the required set.** Decided: conditions C1 to C6 of
   section 13.4 are required before a live broker stores any runner
   secret. This is the recommended option that the maintainer accepted. C7
   is stage 2 work. The maintainer's record line says "1 to 5". An ASK was
   posted ([the ASK comment](https://github.com/NeoTech/agent-swarm/issues/304#issuecomment-7456152385)).
   The maintainer answered: C1 to C6 holds
   ([the correction](https://github.com/NeoTech/agent-swarm/issues/304#issuecomment-7456270803)).

### 13.9 Dropped alternatives

- **Option A, the GitHub App (sections 2 to 12).** The Worker holds the
  App private key and makes each JIT config. Dropped because the maintainer
  chose to store the runner secret, not the App key (2026-12-05). Other
  reasons: on a personal-account repository, the App key in a Cloudflare
  secret has `Administration` (write) and can delete the repository; it
  needs a new App after decision 96 (D5); and each deployer of the Worker
  can read the key.
- **The earlier option B variants (commit `b02e9f5`).** B2 (a
  fine-grained PAT that the Worker uses) and B3 (the App key with a
  challenge pick-up) put a long-lived GitHub credential in the Worker. The
  maintainer chose a short-lived runner secret. B1 (an item that the admin
  makes) is closest to the chosen design. The chosen design adds
  client-side encryption, so the Worker stores no clear secret.
- **A hash of the secret as the unlock key.** A hash cannot be reversed,
  and a hash of a guessable secret gives an offline test. `K` is random and
  separate from the object id.
- **A pick-up that sends `K` to the broker.** The broker would then see
  `K`. The pick-up proves the identity of the recipient (C2), and the
  decrypt is local.
- **The unlock message to `all` or a group.** Refused (C1).
- **A reusable object.** It would be a bearer secret for its lifetime.
  Refused (C3).

### 13.10 Facts not verified against live documentation

In this session we did not fetch the live pages. Stage 1 (section 11)
checks each of these against the live pages and a throwaway repository:

- On a personal-account repository, only the owner has `admin` access, so
  a collaborator cannot call the runner endpoints.
- `generate-jitconfig` needs the same permission as `registration-token`,
  and a fine-grained token with `Administration` (write) can call both.
- How long an unused JIT config stays valid, and its size.
- `runner_group_id` is required by `generate-jitconfig`, and a
  personal-account repository accepts the default group `1`.
- A registration token registers more than one runner in its hour, and
  GitHub accepts each label that the host gives at `config.sh` time.
- The encoded JIT config holds runner credentials, so it is a secret of
  the same class as a registration token.
- A runner made with a JIT config removes itself after one job (section 2
  says so; check again).
- Encryption at rest of Durable Object storage (with C5 this design does
  not need it, as the broker stores only cipher text).
- With a JIT config, the host cannot change the labels that the creating
  agent set at `generate-jitconfig` (13.5, D3, Q2).

Stage 1 checked these facts:
[the stage 1 comment](https://github.com/NeoTech/agent-swarm/issues/304#issuecomment-7456278355)
(8 verified, 0 contradicted, 4 need the live tests L1 and L2).

### 13.11 Implementation status

| Stage | Status | Where |
| --- | --- | --- |
| 1. Verify facts | Done. Read-only. | [Stage 1 comment](https://github.com/NeoTech/agent-swarm/issues/304#issuecomment-7456278355) |
| 2. Edge refusal (C7, edge forms) | Done in this stage. | `worker/src/github_secrets.ts`, `worker/src/token_rules.ts`, `cli/src/secret_forms.rs` |
| 3. Runner secret store (C1 to C4) | Done. | `worker/src/runner_*.ts`; `worker/test/runner_secrets.test.mjs`, `worker/test/runner_hosts.test.mjs` |
| 4. Wrap and pin (C5, C7) | Done. | `cli/src/runner/seal.rs`, `cli/src/runner/store.rs` |
| 5. Create and receive (C6, D1, D2) | Done against a fake GitHub. | `cli/src/runner/`; `worker/test/runner_cli_e2e.test.mjs` |
| 6. Labels of existing runners | Done against a fake GitHub. | `worker/src/runner_labels.ts`, `cli/src/runner/label_work.rs` |
| 7. Backup, console and docs | Done. | `worker/src/web_console_runners.ts`, `docs/admin-guide.md`, `docs/protocol.md`, section 31 |

**Stage 2: what the broker refuses.** `holdsToken` is the one rule for
each client text that the broker stores (decision 6.10): a message body
and its `to` and command fields, a lease key, a module, a branch, a reason,
a channel name and the other stored texts. The message log uses the same
rule as a last guard. Stage 2 adds three forms to it. `coor send` refuses
the same forms before it writes the message to its outbox file.

| Form | Rule | Source |
| --- | --- | --- |
| GitHub token | `ghs_`, `ghp_`, `gho_`, `ghu_`, `ghr_`, `github_pat_` and 20 or more characters. This was already in place before stage 2. | GitHub token prefixes |
| PEM private key | The header line `-----BEGIN <label>PRIVATE KEY-----`, label up to 40 characters of `A-Z`, `0-9` and space. A public key or a certificate is not refused. | RFC 7468, sections 10 and 11 |
| Registration token | 29 characters of `A-Z` and `0-9`, at least one letter and one digit, no letter or digit next to it. | GitHub OpenAPI examples `authentication-token` and `authentication-token-2` (`github/rest-api-description` `96e7bb2a6ec9`). The schema documents no form. If GitHub changes the form, this rule misses it. C6 (JIT config only) does not depend on this rule. |
| Encoded JIT config | Each run of base64 or base64url characters (space, tab, CR and LF included, `=` removed) is decoded from each of the four offsets. The decoded runs of the text hold both `".runner"` and `".credentials"`, in one run or in two: another character that cuts the config (a quote mark, a `\/` escape, a markdown quote) does not hide it. A decoded config (the two JSON keys, each before a `:`) is refused too. A plain scan, no regular expression: an 8 MB run gives an answer and does not exhaust the stack. | Stage 1, finding 3; RFC 4648 |

Decisions taken alone (Autonomous Work Law):

- **One rule, not a new error code.** The three forms go into
  `holdsToken`, so each route and the message log refuse them with the
  answer that they give for a broker token (HTTP 400 `bad_request`). A
  new code would tell a sender which form matched. Dropped: a separate
  check in each route.
- **The PEM header is enough.** The broker refuses the text at the
  header. It does not parse the key. Dropped: a refusal only for a full
  key block, which a cut message would pass.
- **The registration token form is a heuristic.** It can refuse an
  unrelated 29-character upper-case code with a digit. This cost is small
  in a coordination channel. Dropped: no check, because C7 names the form.
- **The CLI checks too.** The private outbox of `coor send` is a file on
  the host. A refused secret must not be in it. Dropped: a check on the
  broker only.
- **No fixed form of a `runner_secret` body yet.** That message kind does
  not exist. Its body check (C7, second part) comes with the stage that
  adds the kind.

**Plan after stage 2.** Stages 3 to 6 of section 11 describe option A
(the App in the Worker), which is dropped (13.9). Section 13 needs these
stages instead (they replace stages 3 to 6 of section 11). Each stage is
one draft PR with tests:

- **Stage 3. Runner secret store** (broker): the `runner-secrets` routes of 13.2
  (reserve, store, pick-up, cancel, expiry alarm), the `runner_creator`,
  `labels` and `protected_labels` channel settings, and C1 to C4 with
  their audit lines. A test double gives each secret. It is not deployed to a
  live broker before stage 5.
- **Stage 4. Wrap and pin** (CLI): the X25519 key of the receiving agent, the
  wrap of `K` (C5), the key pin and the `runner_secret` body check of
  C7.
- **Stage 5. Create and receive** (CLI): the creating CLI makes a JIT config only
  (C6) with the token of Q1, against a fake GitHub; the receiving CLI
  starts the runner with `ACTIONS_RUNNER_INPUT_JITCONFIG` and a new
  0700 directory (stage 1, findings 1 and 2), and the job-started hook.
  A live broker can store a runner secret only after stages 3 to 5 and
  the tests that show C1 to C6.
- **Stage 6. Labels of existing runners**
  ([requirement of 2026-12-09](https://github.com/NeoTech/agent-swarm/issues/304#issuecomment-7562679344)):
  `coor runner labels <runner name> --add|--remove|--set`, and the labels
  in `coor runner list`. Section 13.7 puts no GitHub credential in the
  Worker. Thus the creating CLI calls the GitHub label endpoints with
  the token of Q1, and the broker checks the labels against the channel
  settings and the caller role (D3), and writes the audit line. This
  needs no runner secret and does not depend on C1 to C6. It can come
  before stage 3 if the fleet needs it first.
- **Stage 7. Backup, console and docs**: stages 7 and 8 of section 11.

### 13.12 The implementation of stages 3 to 7

The owner asked on 2026-12-09 for all the remaining work, so stages 3 to 7
are one pull request. Each row is a decision taken alone (Autonomous Work
Law) where the code differs from 13.2 or from sections 5 to 9.

| Decision | Why | Dropped |
| --- | --- | --- |
| One route, `POST .../runners`, with typed operations. | Each operation has the same limits, the same secret check and one transaction. | The `runner-secrets` routes of 13.2. |
| A host is approved one time (sections 7.2, 7.3 and D3), and then asks with a typed request. | Issue #304 asks for it: "an approved host", "an unapproved host is refused". The text message of 13.2, step 1 has no check. | Approval of each runner by the creating agent (13.7, D6). |
| The host is a normal agent with a `worker` token (D4). There is no GitHub sign-in of its operator. | The approval of an admin, with the fingerprint, is the decision. The Worker has no GitHub credential for a later check of the operator. | The owner check of 7.2 and 7.4. |
| The broker makes the unlock message itself, as the event `runner_secret` from the creating agent, in the transaction of the store. | C1 and C7 hold by construction: no client can send this event, to another agent or with a clear key. | A message kind that a client sends and the broker checks. |
| The unlock key is wrapped with two exchanges: the ephemeral key and the static key of the creating agent. The host pins the fingerprint of that static key. | The `from` field is a claim of the broker. With the static key, a broker cannot make a secret of its own for a host. | The pin of the agent id only (13.2, step 7). |
| New crate `x25519-dalek` (BSD-3-Clause). | The host key must stay, and X25519 keys of `ring` are for one use. "No new crate" in 13.2 was wrong. | An own implementation of X25519. |
| The creating agent polls: `coor runner serve`, each 15 seconds. `labels`, `remove` and `list` do the work at once when they run in the folder with the GitHub token. | One process with the token, and no new event for each request. | Work in `coor monitor`. |
| `self-hosted` is added to each runner by the creating agent, and no setting can name it. | A workflow that uses `[self-hosted, <label>]` finds the runner. | Only the labels of the request. |
| No setting `repository_id`. | The fine-grained token is for one repository. The client follows no redirect and compares `full_name` with the channel. | The check of section 5. |
| With `wide_permission`, an organization also uses the repository endpoints. | An organization can have no runner groups in its plan. | A refusal of these organizations. |
| Checks 1 and 2 of D2 apply to a public repository. A private one has the hook and the ephemeral runner only. | The token of Q1 has no right to read the files of a private repository. A person with no access to it cannot fork it. | The permission `Contents` (read) for the token. |
| The settings, hosts and runners are not in a backup. A restored channel asks for new approvals. | An old backup must not give a revoked host its approval again. | Section 8, "Restore from a backup". |
| A refused pick-up has one audit entry for each agent and object. | A loop of requests must not push older security entries out. | One entry for each try. |
| The kill switch of the channel revokes each host. | Section 7.6. | |
| `coor runner add` needs Linux or macOS. | The hook and the process group need them. WSL works on Windows. | A PowerShell hook in this change. |

**Labels of existing runners.** The broker cannot read GitHub, so it takes
the order, and the creating agent first sends the labels that it read and
the labels that will follow. The broker compares this plan with the order,
checks each label that changes, and writes the audit entry before GitHub
changes. A runner with a protected label needs an `admin` for each change
of its labels: a new label on it also sends other jobs to it.

**What stays a risk.** A job runs as the OS user of the host. It can read the
files of that user, also the host key and the `worker` token in `~/.coor`.
With these, code in a job can ask for more runners of the same labels until
the host is revoked. The admin guide thus asks for an own OS user and an own
token for each host. An attacker who controls the creating agent has the
GitHub token (13.5, last row).

**Not verified live.** No test used GitHub. The live test L1 needs a
fine-grained token of the owner and a throwaway repository: steps 1 to 6 of
the admin guide, with one `workflow_dispatch` job.

[rest-runners]: https://docs.github.com/en/rest/actions/self-hosted-runners
[app-perms]: https://docs.github.com/en/rest/authentication/permissions-required-for-github-apps
[rest-delete]: https://docs.github.com/en/rest/repos/repos#delete-a-repository
[rest-protect]: https://docs.github.com/en/rest/branches/branch-protection
[autoscale]: https://docs.github.com/en/actions/hosting-your-own-runners/managing-self-hosted-runners/autoscaling-with-self-hosted-runners
[remove]: https://docs.github.com/en/actions/hosting-your-own-runners/managing-self-hosted-runners/removing-self-hosted-runners
[harden]: https://docs.github.com/en/actions/security-for-github-actions/security-guides/security-hardening-for-github-actions#hardening-for-self-hosted-runners
[fork-approve]: https://docs.github.com/en/actions/managing-workflow-runs-and-deployments/managing-workflow-runs/approving-workflow-runs-from-public-forks
[rest-perms]: https://docs.github.com/en/rest/actions/permissions
[hooks]: https://docs.github.com/en/actions/hosting-your-own-runners/managing-self-hosted-runners/running-scripts-before-or-after-a-job
[groups]: https://docs.github.com/en/actions/hosting-your-own-runners/managing-self-hosted-runners/managing-access-to-self-hosted-runners-using-groups
[personal]: https://docs.github.com/en/account-and-profile/setting-up-and-managing-your-personal-account-on-github/managing-personal-account-settings/permission-levels-for-a-personal-account-repository
[jwt]: https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/generating-a-json-web-token-jwt-for-a-github-app
[inst-token]: https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/generating-an-installation-access-token-for-a-github-app
[rest-apps]: https://docs.github.com/en/rest/apps/apps
[app-keys]: https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/managing-private-keys-for-github-apps
[rest-collab]: https://docs.github.com/en/rest/collaborators/collaborators#get-repository-permissions-for-a-user
[cf-secrets]: https://developers.cloudflare.com/workers/configuration/secrets/
[cf-crypto]: https://developers.cloudflare.com/workers/runtime-apis/web-crypto/
