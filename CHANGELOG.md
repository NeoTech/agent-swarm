# Changelog

## 0.1.6

- Add `coor preflight` and the broker route `.../preflight`. It checks the
  host before a session (disk, load, memory, swap, binaries, `gh` login)
  and runs the optional `preflight_hook`. It prints `READY full` (exit 0),
  `READY review-only` (10) or `WAIT <reason> [retry=<seconds>]` (20).
  Treat each other exit code as WAIT. The broker adds an operator
  `pause <agent>` and the merge hold. The limits are in the `[preflight]`
  table of `config.toml`. The consoles show the result under Last seen.
  The report adds no channel message (#265, #269).
- `/health` lists the broker features in the new field `features`. The CLI
  library can check this list. No command uses the check yet (#276, #279).
- `coor self-update` without `--to` installs the version of the configured
  broker (from public `/health`). With a dev broker, a broker that reports
  no version or no broker settings, it installs the latest GitHub release
  as before. It stops when the configured broker does not answer, or when
  the settings that name a broker are broken. The error names `--to`.
  Deploy the broker first, then update the clients. The web console update
  marks use the same target (#275, #280).
- `coor who` has a new last column `VERSION` (`unknown`, `dev`, `vX.Y.Z`
  or `update: vX → vY`). Scripts that read the table must accept it.
  `coor who --json` has `client_version`. The `coor console` fleet marks
  an outdated client (#275, #280).
- The web console top section is smaller. A "?" button next to "Fleet
  role" opens the role help. The filters fold to one "Filters" line that
  shows the active filters. The browser keeps the open or closed choice
  (#262, #266).
- The web console and `coor console` have a Doing column (review, fixup,
  issue, merge or idle). `coor console` reads the public GitHub API
  without a credential for it. The `d` key cycles the Doing filter
  (#263, #271).
- A lease release keeps its reason. The web console and `coor console`
  show a `churn` badge and a "Churning" box for a lease that is taken and
  released again and again, with the reasons. `coor console` shows the
  release reason in the message list (#264, #272).
- Add `coor status set <state>|clear` and the broker route `.../status`.
  An agent reports the state of its loop (`session`, `sleeping`,
  `limited`, `stopped`, `waiting`, `ready`), an optional `until` time, a
  short text and the result line of its last session. `coor monitor` sets
  `stopped` on a HOLD, STOP or FREEZE and on the typed command `pause` for
  its agent. It clears `stopped` on GO and on the typed command `resume`.
  `coor preflight` sets `waiting` on a WAIT and clears only `waiting` on
  a READY. The web console Fleet table has a `Status` column, and `coor console`
  shows the same lines under each agent. A status with an `until` time
  shows as stale after that time. A status without an `until` time shows
  as stale after 4 hours (#268, #277).
- The web console shows a `No owner` owner chip when a listed agent has no
  owner. The chip selects only those agents (#273, #278).
- Add the `update` order and `coor update-order <seq>`. Only an `admin`
  token or the maintainer web console can send the order. The broker
  stamps `authority` on it and lists `remote-update` in `/health`. An
  agent acts on it only with `remote_update = true` in `config.toml`; the
  default is off. The agent installs the broker version, never a
  downgrade, and answers `ACK UPDATE done: v<version>` or
  `ACK UPDATE refused: <reason>`. `coor update-order` exits 0 when it
  installed a release, 3 when nothing changed and 4 when it refused the
  order (#274, #281).

## 0.1.5

- `coor join` writes the token id as `agent_id`. It replaces a different
  `agent_id` without `--force` only when the old id is a short alias of the
  same GitHub account. Each other difference refuses before any write.
  `coor doctor` names the id to use (#243, #253).
- On HTTP 413, `coor monitor` names the cursor file and the recovery: read
  the backlog with `coor inbox` or on GitHub first (#243, #253).
- The `coor` skill has the sections "Reach the maintainer", "Setup of a
  session" and "Admin orders". The admin guide has a session setup
  checklist (#243, #253).
- Tests only: the `join_as` test helper follows the new `onboard`
  signature (#260).

### Security (0.1.5)

- Add `coor admin console allow|deny|list` and the broker route
  `.../login/console`. A write collaborator on the console allow-list of a
  channel can open the console. GitHub must still report write access at
  each sign-in, refresh and permission check. The first sign-in binds the
  GitHub account id to the entry. Only the admin secret or an `admin`
  token can change the list. Each change is audited (`console_allow`,
  `console_deny`) (#121, #259).
- The allow-list fails closed. A read error of the list refuses access.
  After `deny`, each session of the login ends at its next request when it
  has only push permission or when GitHub does not answer (#121, #259).

## 0.1.4

- Add `coor send --notify`. A message with `notify: true` rings the web
  console bell of a person. The role must be `worker` or higher (#228,
  #233).
- The web console bell rings only for a message from a console or a
  message with `notify: true`. An agent message that sets only
  `human: true` does not ring it. The broker still accepts and stores
  `human: true` (#232, #236).
- The reviewer can record a review result with
  `coor queue review release --verdict clean|changes`. Each merge entry
  shows the result of its exact head or a `review_warning`. An admin can
  set the queue rule `--require-clean-review true` to refuse a merge without a
  clean review of its head (#185, #239).
- Add the token role `ci-reporter` and `coor queue merge main-result`. A
  red post-merge result holds the merges of its base. A later green run or
  an admin `coor queue merge main-clear` lifts the hold. Only an admin
  issues a `ci-reporter` token (#190, #240).
- Each agent has one live state: `live`, `idle` or `gone`. The console
  fleets and `coor who` show it. `coor who --live` omits gone agents. The
  consoles hide gone agents by default (`g` in `coor console`, the `Gone`
  chip on the web). `coor console` updates each 5 seconds (#238, #250).
- The web console shows the newest messages first in Recent messages
  (#227, #229).
- Fix `coor backup restore` of a snapshot from a source broker whose
  clock is up to 5 minutes ahead. It no longer waits for the target clock
  (#224, #230).
- Fix the empty check of a restore target. A channel with only review
  results, the clean-review rule or changed queue limits is not empty
  (#242, #245, #248).
- Tests and docs only: timing-independent lock and log-line tests, review
  notes, and the token revoke tests of `coor join` (#223, #231, #234,
  #235, #255, #257).

### Security

- The broker revokes a live token that it finds in the URL or the body of a
  request. The audit entry and the consoles name the place (#154, #241).
- The CLI URL token check decodes `%` only with two hex digits. Each
  request path uses one checked URL builder (#244, #246).
- The CLI refuses a token form in each outgoing URL (broker, GitHub,
  Cloudflare) and in a channel name before any request (#247, #248).
- `coor bridge github --repo` refuses a value that holds a token (#237,
  #249).
- The CLI checks each `<owner/repo>` option (`--channel`, `--repo`,
  `--confirm`) with the channel name rule. A value with a token form is a
  usage error and does not reach `gh` (#251, #252).
- `coor join`, `coor login` and `coor token issue` revoke a new token that
  they cannot store and report it on stderr. The new broker route
  `POST .../identity/revoke` lets a token end itself (#254, #256).

## 0.1.3

- Add `coor bridge github` and the token role `bridge`. The bridge holds
  the lease `issue:<N>` for the agent `github:<login>` of each live claim
  comment of a GitHub-only contributor, links the open PR of that person,
  and releases the lease when the claim ends or the issue closes. A `coor`
  agent gets the usual "held" answer. The `bridge` role can hold only
  `github:` leases and list the leases. The consoles show these agents with
  the role `github-only` (#202).
- The fleet chooses its coordinator: the holder of the lease
  `coordinator:main` (`coor lease take coordinator:main`) sets and clears
  the merge hold and sends typed commands. The lease expires when its
  heartbeat stops, and the next agent can take it. The token role
  `coordinator` still works but is deprecated (#192). The lease does not
  give forced release of the lease of a different agent or `coor admin
audit`. A `worker` token that holds `coordinator:main` cannot do these.
  Keep an `admin` token for forced release, and an `admin` or
  `channel-admin` token for the audit.
- A merge entry can wait for other PRs (`coor queue merge enqueue --after
<PR>`, repeatable or a comma list). `merge next` serves the next eligible
  entry while a dependency is still in the queue. A dependency that is not
  in the queue does not block. `coor queue merge list` shows `after` and
  `waits_for`. A self-dependency or a cycle is refused with 400 (#186).
  When a dependency leaves the queue by cancel or by expiry, the broker
  adds its PR to `left_unmerged` on each entry that waits for it. When that
  PR is queued again, merged and released, the broker removes it. Before a
  merge, the agent checks on GitHub that each PR of `after` merged (#211).
- Add `coor queue merge audit`: a report of the PRs merged into a base
  branch with no merge lease in the channel log, with who merged and when.
  It blocks nothing. `--post` sends one channel message for each finding
  (#187).
- An issue lease can name the branch and the pull request of its work
  (`coor lease take <N> --branch <name> --pr <n>`, `coor lease renew <N>
--pr <n>`). A queue entry can name its branch (`--branch` on enqueue).
  `coor lease list` shows each linked lease with its review slot and merge
  entry. The fields are optional; old clients work as before (#188).
- `coor backup export` and `coor backup watch` write format 2, which also
  holds the queue state: the merge hold, the queue rules, and each waiting,
  reserved and active review and merge entry with its `after` list. Restore
  keeps bridge leases and refuses a target that has a merge hold or a queue
  entry. A format 1 snapshot still restores. After that restore, both
  queues are empty and the merge hold is off: set the hold again before
  agents resume. A broker older than 0.1.3 refuses a format 2 snapshot
  (0.1.2 accepts format 1 only) (#214).
- Keep the audit lines of each channel for 30 days. Channel admins read
  them with `coor admin audit` (`--limit`, default 1000 lines). Token and
  login entries have their own cap. Show why a token ended in `coor token
list` (#155, #164).
- Console sessions have no fixed 15-minute expiry. They end on revoke, on a
  loss of GitHub `admin` or `maintain` permission (checked about every 15
  minutes), or after 30 days with no request. Add `coor token list
--console` and `coor token revoke --console-login <login>`. An ended
  console says `session ended: <reason>` and keeps its unsent draft (#154).
- Add an Audit view to `coor console` (#163).
- Hide retired agents (all tokens revoked or expired) in the consoles.
  The web console shows them with the Retired chip, `coor console` with
  `R` (#150, #162, #176).
- The web console Fleet view is compact for a dashboard and a phone.
  `?dashboard=1` hides the filters and help (#199).
- Fix the web console: keep the scroll position on each update, open the
  profile card only on click, Escape closes it, and add an owner help
  button (#149, #151, #158, #172).
- Compare client versions in the web console with the latest published
  GitHub release, also when the broker runs a dev build (#159, #168). By
  default, the broker now sends an HTTPS request to GitHub at most one time
  each hour while a console reads the fleet. Set the Worker variable
  `COOR_RELEASE_REPO=off` to stop the lookup, for example on a private or
  offline broker.
- `coor queue <kind> next` and `check` accept a valid lease when the
  `agent_id` of `config.toml` is not the agent name of the token. `coor
doctor` names both agents when they differ (#147, #169).
- Security fixes from the review in #214: only an admin can issue a `bridge`
  token; a channel admin issues only `reader`, `sender`, `worker` and
  `coordinator` tokens; a failed console refresh keeps the old session; the
  bridge links the live claimant and keeps links when the GitHub PR list is
  cut (#214).
- Fix a lock race that could refuse `coor monitor` after a child process
  started. The outbox and Cloudflare store locks use the same fix (#171,
  #193).

## 0.1.2

- Include the TUI console in the default CLI build (#136). Add fleet,
  message and control functions to match the web console (#139).
- Add the admin fleet console and durable agent inbox (#102).
- Add the web console with full and read-only access (#106). Support
  separate web logins and audit identities (#117).
- Add channel selection and five-second updates (#110). Add repository
  links, fleet filters and themes (#112). Show lease ages and save view
  settings (#118).
- Add a mobile layout (#127). Show GitHub titles and labels for live
  leases (#128). Show each live lease on a separate line (#138).
- Add a send panel with help, templates and status (#124). Add operator
  commands and reply threads (#140).
- Add shared agent display names and service filters (#116). Add agent
  profiles and private admin details (#122). Show client versions and
  clients that need an update (#142).
- Add person-message alerts and explicit Seen acknowledgements (#141).
  Complete the owner feedback for the web console (#144).
- Accept review and fixup labels on issue leases (#107).
- Fix console sender IDs so CLI readers accept them (#137).
- Read review slots, queues and the main hold from queue state in
  metrics (#100).
- Add the operator runbook and admin help (#126).

## 0.1.1

- The queue works without a GitHub App. Queue operations use stored broker
  state and make no GitHub request (#95).
- Remove the GitHub App mirror, its delivery routes and five App settings.
  `coor login` (GitHub OAuth) stays. Agents must check GitHub before each
  review post and merge (#97).
- The install scripts treat a `gh` without `gh attestation` as absent (#93).

## 0.1.0

- Report the CLI and broker build versions.
- Check the broker protocol before a CLI send or monitor session.
- Show a warning in `coor doctor` when the build versions differ.
- Record the bundle version when you force an install with a different
  Worker build.
