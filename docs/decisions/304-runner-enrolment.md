# 304: runner enrolment service (design)

Status: proposed - waits for the maintainer. This record is a design. It
adds no code. The decisions in the last section wait for the maintainer.
The other parts are proposed by an agent (Contributor Trust) and the
maintainer can change them.

This record has two options. **Option A** (sections 1 to 12) is the GitHub
App design: the Worker holds the App key and makes each runner config.
**Option B** (section 13) is the approach that the maintainer described on
Discord on 2026-12-05: an admin gives a token to the Worker, the Worker
keeps it in Cloudflare secret storage, and the receiving host picks it up
with a challenge. That text was relayed by a contributor. It is not a
recorded decision. Section 13.7 gives the recommendation, and the three
questions for the maintainer.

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

Section 13.6 shows which of these decisions option B removes, changes or
keeps.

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

## 13. Option B: admin-supplied token, Worker-held, challenge pick-up

### 13.1 Source and reading

The user relayed these words of the maintainer from Discord (2026-12-05,
11:16 PT). They are input for the design. They are not a recorded
decision:

> "i think .. it should get stored in the cloudflare vault thingy by the
> runtime and somehow possible to pickup using a challenge"
>
> "so "admin" with the token access. can hand it to runtime that sticks it
> in vault hashed / the "hash" key gets passed to the receiver / that can
> pick it up"

Our reading: an admin who has GitHub access gives a token to the Worker.
The Worker keeps the token in Cloudflare secret storage under a hashed key.
The hash goes to the receiving host. The host picks the token up when it
answers a challenge of the Worker.

Three points of this reading are not clear. Section 13.2 gives variants for
each point.

### 13.2 Variants

**(i) Which token the admin gives.**

- **B1. A short-lived item that the admin makes.** The admin calls
  GitHub, gets a runner registration token (valid for one hour, usable for
  more than one runner) or one JIT config (one runner, fixed labels), and
  gives it to the Worker. The Worker holds no GitHub credential of its
  own. The admin must act again for each runner (JIT config) or each hour
  (registration token).
- **B2. A long-lived GitHub credential that the Worker uses.** The admin
  gives a fine-grained personal access token (PAT), limited to the one
  repository and to the runner permission of D1. The Worker uses it to
  make one JIT config for each create, as in option A. The PAT never
  leaves the Worker. The host gets only a JIT config.
- **B3. The App key as the admin-supplied token.** The admin gives the
  App private key (option A, D5). This is option A with the pick-up of
  13.3. It is listed because it is where B2 goes if the PAT is replaced
  by an App.

**(ii) Who rotates the token, and when.**

- **R1. The admin, by hand.** B1: each time (the item expires in one hour
  or after one use). B2: before the PAT expires, and at once on a
  suspected leak. The Worker shows the age of the token and, for B2, the
  expiry date that GitHub reports, and writes a `runner_token_age` audit
  line 14 days before expiry. B3: on a schedule that the admin sets (for
  example each year) and on a suspected leak, with the GitHub two-key
  overlap ([App private keys][app-keys]).
- **R2. The Worker, automatically.** Not possible for B1 (the Worker has
  no credential to make a new item) and, as far as we know, not possible
  for B2 (GitHub has no API that rotates a fine-grained PAT). For B3 the
  installation token is already new for each request; only the App key
  needs R1.

**(iii) One pick-up per host, or reusable.**

- **P1. One-time handle for each host enrolment.** The handle (the "hash")
  opens one enrolment. The host answers the challenge and registers its
  Ed25519 public key (D4) in the same request. The broker then deletes the
  handle. After that, each create is a signed request with a fresh broker
  challenge, and each JIT config goes to the host one time.
- **P2. One-time handle for each runner.** The admin (or the Worker) makes
  one handle for each runner. The host picks up one JIT config with it.
  This matches B1, where each item is made by the admin.
- **P3. A reusable handle.** The host keeps the handle and uses it for each
  pick-up. The handle is then a bearer secret with the power of the token
  behind it.

**The challenge.** A challenge proves only what the host holds. If the
host holds only the hash, the answer proves only that it knows the hash:
the hash is then a password, and a copy of it is as good as the token.
For this reason each variant here binds the pick-up to a host key: the
broker sends a random nonce (32 bytes, 120 s, single-use), and the host
signs it, with the handle id, the channel and the time, with the private
key of D4. The handle is a random id (not a hash of the token, so it
gives no offline test of a guessed token) and it is useful only with the
key. The handle can go to the host operator out of band, as the
fingerprint in 7.2. It never goes into a `coor` message, GitHub text or an
agent session, as the handle is still a step toward the token.

### 13.3 Storage in Cloudflare

These are the storage choices for the token that the admin gives. The
facts are from the Cloudflare documentation as we know it. In this session
we could not fetch the live pages (see 13.8).

| Choice | Who writes | Who can read | Notes |
| --- | --- | --- | --- |
| S1. Worker secret ([Workers secrets][cf-secrets]) | The admin, with the Cloudflare API or `wrangler`, as `coor install` stores the admin secret. Not the Worker at run time. | The Worker code. Each account member who can deploy a Worker version can deploy code that reads it. Not visible in the dashboard after it is set. | A change makes a new Worker version. |
| S2. Secrets Store ([Secrets Store][cf-store]) | The admin, with the Cloudflare API or dashboard. As far as we know, the Worker binding can only read. | The Workers that have a binding, and the account roles of Secrets Store. | Account-level store, encrypted. A Worker that writes it needs a Cloudflare API token with write access to the store: a second high-value secret in the Worker. |
| S3. Worker-side envelope encryption | The Worker, at run time: AES-GCM with a key in a Worker secret (S1); the cipher text in the Durable Object storage of the channel. | The Worker code (and so each deployer, as S1). | The only choice where "the runtime sticks it in the vault" without a Cloudflare API token in the Worker. Storage is encrypted at rest by Cloudflare as well. |

What Cloudflare storage gives: encryption at rest, and no read-back of a
secret through the dashboard or the API. What it does not give: protection
from a person who can deploy code to the Worker, or from the Cloudflare
account owner. As far as we know, the Cloudflare audit log records a
change of a secret, not each read. The broker audit (section 9) records
each use.

"Hashed" in the relayed text: a token that the Worker must use later cannot
be stored as a hash only, because a hash cannot be reversed. We read
"hashed" as "the key of the stored item is a hash or an opaque id", not
"the token is stored as a hash". The token is stored encrypted (S1, S2 or
S3).

**Recommended storage:** S1 for a credential that the admin sets one time
(B2, B3). S3 for items that come and go at run time (B1). S2 only after
stage 1 shows that a Worker binding can read it without a redeploy and that
the plan of the account has it. Dropped: a Worker that writes S2 with a
Cloudflare API token (a second high-value secret for no gain over S3).

### 13.4 Flows of B

B2 with P1 (the recommended form, see 13.7):

1. The admin makes a fine-grained PAT (one repository, the D1 permission,
   an expiry) or, for B3, the App key. The admin stores it with
   `coor runner token set <owner>/<repo>` (S1 through the Cloudflare API,
   or S3 through an admin-only HTTPS route with `Cache-Control: no-store`).
   The CLI reads it from standard input, never from an argument.
2. The admin runs `coor runner invite <owner>/<repo> --labels a,b`. The
   broker makes a handle (random id, 7 days, single-use) for one host with
   these grants and gives it to the admin one time. `runner_invite` audit
   line (handle id prefix only).
3. The host operator runs `coor runner enrol <owner>/<repo> --handle <id>`
   (the CLI reads the handle from standard input). The CLI makes the host
   key, asks for a challenge, signs it, and sends the public key. The
   broker checks the handle, the signature and the GitHub access of the
   operator (as 7.2), stores the host as approved with the grants of the
   handle, and deletes the handle. `runner_enrol` audit line.
4. Create, remove and revoke are the same as 7.4 to 7.6, with a broker
   challenge in place of the client nonce.

B1 with P2: the admin makes a JIT config, gives it to the Worker (S3) with
a handle, and gives the handle to the host. The host answers the challenge
and gets the config one time. The broker deletes it at pick-up or after 15
minutes. The Worker makes no GitHub call.

### 13.5 Security analysis

Each row gives the gain of the attacker. "Token" is the item that the
admin gives to the Worker.

| Attack | A (App key) | B1 (admin item) | B2 (PAT) | B3 (App key, challenge) |
| --- | --- | --- | --- | --- |
| Leaked Worker secret or storage | The App key: each repository of each installation, with the App permission (D1: on a user-owned repository, `Administration` write: delete the repository, change branch protection). Until the admin deletes the key in GitHub. | The items in storage at that time: a JIT config starts one runner for its labels (the next job, its secrets and `GITHUB_TOKEN`). A registration token registers any number of runners with any labels for up to one hour. | The PAT: it acts as the admin person on the one repository with the D1 permission, until the PAT expires or the admin revokes it. GitHub records the actions as the admin person. | Same as A. |
| Stolen handle ("hash") | No handle. The fingerprint is not a secret. | Nothing without the host key (13.2). With P3 and no key binding: the token. | Nothing without the host key. With P1 the handle is gone after enrolment. | Same as B2. |
| Compromised host | The host key: creates within the grants of that host, until revoke. Each runner takes jobs of its labels. | The items that it picked up. A registration token lets it register persistent runners with any label for one hour: this goes around D2 control (4), D3 and the label grants. A JIT config does not. | Same as A. The PAT is never on the host. | Same as A. |
| Replayed challenge or request | The time window and the single-use nonce (section 6). | Single-use broker nonce, 120 s, bound to the handle and the channel. | Same as B1. | Same as B1. |
| Token scope | One App, narrowed to one repository for each request. | One runner (JIT config) or one repository (registration token). | One repository, D1 permission, as the admin person. | As A. |
| Token lifetime | App key: until deleted. Installation token: one hour, in memory. | One hour, or one use. | Until the PAT expiry. | As A. |
| Where the token is visible | Worker secret, Worker memory. | The admin shell (one time), Worker storage, the host (for a JIT config: in the runner environment). | The admin shell (one time), Worker secret, Worker memory. | As A. |
| Revocation | Delete the App key or uninstall the App. Revoke a host (7.6). | Wait for expiry (one hour). A JIT runner can be deleted. | Revoke the PAT in the GitHub settings of the admin. Revoke a host. | As A. |
| Audit | Broker audit lines; GitHub records the App as actor. | Broker audit for pick-up; the GitHub actor is the admin person. | Broker audit; the GitHub actor is the admin person, so a broker action and a hand action look the same on GitHub. | As A. |
| Fork pull request on a public repository | D2 applies. | D2 applies. A registration token also goes around control (4). | D2 applies. | D2 applies. |

In each variant, the token, the handle and the JIT config never go into a
`coor` message, a log line, an audit line, GitHub text or an agent
session. Stage 2 (edge refusal) adds the fine-grained PAT form
(`github_pat_`), the classic PAT form (`ghp_`) and the registration token
form to the refused text, next to `ghs_` and PEM keys. The broker refuses a
classic PAT at `token set`: it cannot be limited to one repository.

Main results:

- B1 with a registration token breaks the scope of #304 ("no registration
  token to a requester") and the D2 control (4). B1 with a JIT config is
  safe but needs the admin for each runner, so the host is not "approved
  once".
- B2 removes the new App (D5), but the stored credential acts as a person,
  cannot be narrowed for each request, and needs a manual rotation.
  Decision 96 dropped PATs for the same reasons.
- B3 is option A plus the challenge pick-up. It keeps the narrow,
  per-request installation token and adds the one-time enrolment handle.

### 13.6 D1 to D6 under option B

| Decision | B1 (admin item) | B2 (PAT) | B3 (App key) |
| --- | --- | --- | --- |
| D1 App permission | Removed for the Worker: it holds no GitHub credential. The admin uses their own access. | Changed: the PAT needs the same permission (`Administration` write on a user-owned repository). The opt-in stays. | Kept. |
| D2 Fork code | Kept. Only JIT configs are allowed, never a registration token. | Kept. | Kept. |
| D3 Protected labels | Kept, as a handle that names a protected label needs `admin`. | Kept. | Kept. |
| D4 Host credential | Changed: the Ed25519 key also answers the pick-up challenge. | Changed: the same, and the one-time handle (P1) carries the approval. | Changed: as B2. |
| D5 New App | Removed. | Removed (replaced by a PAT). | Kept. |
| D6 Who approves | Changed: only the person who makes the item can approve, so each runner waits for the admin. | Changed: the person who makes a handle approves. The same roles as D6. | Changed: as B2. |

### 13.7 Recommendation

**Recommended: B3 with P1 and R1.** The admin supplies the App key (one
time, Worker secret S1, the admin rotates it). The host enrols with a
single-use handle and answers a broker challenge with its own key. The
Worker makes each JIT config with a narrowed installation token, and each
config goes to its host one time.

Why: it keeps the idea of the maintainer (the admin hands the secret to
the runtime, the runtime keeps it in Cloudflare secret storage, the
receiver picks it up with a challenge). It keeps the narrow, one-hour,
one-repository installation token of option A. No long-lived token and no
registration token reaches a host. The handle makes the approval one step
for the admin.

Dropped:

- **B1** (the admin acts for each runner, or the host gets a registration
  token that goes around D2 and D3).
- **B2** (a PAT acts as a person, cannot be narrowed for each request,
  needs a manual rotation, and decision 96 dropped it). B2 is the fallback
  if the maintainer does not want a new App: then only a fine-grained PAT
  for one repository, with an expiry of at most 90 days.
- **P3** (a reusable handle is a bearer secret).
- **A hash-only challenge** (the hash becomes a password).

Questions for the maintainer, each with the recommendation:

1. **Which token is stored?** Recommended: the App private key (B3). The
   Worker makes a JIT config for each runner. Fallback: a fine-grained PAT
   for one repository (B2).
2. **Who rotates it?** Recommended: the admin, by hand (R1): the App key
   each year and at once on a suspected leak, with the GitHub two-key
   overlap. The installation token is new for each request. The Worker
   reports the age of the key.
3. **One pick-up per host, or reusable?** Recommended: one pick-up per
   host (P1). The handle is single-use and expires after 7 days. After
   enrolment each runner config goes to its host one time, after a signed
   challenge.

### 13.8 Facts not verified against live documentation

In this session we could not fetch the live pages (the fetch needed an
approval that the session did not have). Stage 1 checks each of these:

- Secrets Store: whether a Worker binding can only read, its plan and
  limits, and its access roles.
- Whether a change of a Worker secret makes a new Worker version, and
  whether the Cloudflare audit log records reads of a secret.
- Encryption at rest of Durable Object storage.
- The maximum lifetime of a fine-grained PAT, whether it can hold the
  runner permission of D1, whether GitHub reports its expiry in a response
  header, and that GitHub has no API to rotate it.
- That a registration token can register more than one runner in its hour.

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
[cf-store]: https://developers.cloudflare.com/secrets-store/
