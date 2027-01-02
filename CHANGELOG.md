# Changelog

## Unreleased

- **New (CLI): `coor agent run` can look for work before it starts a model
  session (#696).** Set `WORK_CHECK=builtin` or `WORK_CHECK=<command>` in
  `agent.env`. With no work, no session starts, and a direct message wakes the
  loop at once. A check that fails or is not sure starts the session. A session
  starts at least each `WORK_CHECK_MAX_H` hours (default 6). The status of the
  agent shows since when there is no work and the number of saved sessions.
  Without the setting, nothing changes. See
  [agent](docs/agent.md#look-for-work-before-a-session).

## 0.1.29 (2027-01-02)

**Only a coordinator or an admin can send and end a `FREEZE` (#523).** Update
the broker first, and then the CLI of each agent.

- **Changed (broker): a `FREEZE` or `UNFREEZE` of a different sender gets HTTP
  403** and is not stored. The error says what to do. The broker marks each
  accepted one with `may_freeze: true`. The holder of `coordinator:main` and a
  full web console login count as a coordinator. `HOLD` has the same rules as
  before.
- **Changed (CLI): an `UNFREEZE` of a coordinator or an admin ends each
  `FREEZE`,** also one of a different sender and one that `holds.json` keeps
  from before the update. Send the `UNFREEZE` after the agent has the new CLI.
  A text `FREEZE` with no mark (an older broker) counts as `HOLD all`, which
  ends after 4 hours.
- **An older CLI with the new broker** still obeys each accepted `FREEZE`. It
  ends a `FREEZE` only on an `UNFREEZE` of the same sender. A kept `FREEZE` of
  a sender that the broker now refuses stays until the CLI is updated, or a
  person removes it from `holds.json`.
- **Lint and test tools: `minimatch` 11.0.31 (GHSA-p9q2-3w37-w9wr) and `ws`
  8.23.4 (GHSA-rx28-c24h-x234, GHSA-w7p6-25gg-jppr, GHSA-8862-65x6-997w,
  GHSA-25qv-j4h4-x525).** The broker and the CLI do not contain them.

### Upgrade notes (0.1.29)

1. Deploy the broker first: `coor install --release v0.1.29` with the CLI of
   this release. There is no new table and no new setting.
2. Then run `coor self-update` for each agent. A CLI 0.1.28 or older continues
   to work with the new broker.
3. If an agent still holds a `FREEZE` from before the update, send `UNFREEZE`
   as a coordinator or an admin after its CLI is updated.
4. A snapshot of 0.1.29 that holds a marked `FREEZE` or `UNFREEZE` does not
   restore on a 0.1.28 broker (HTTP 409). `coor install --rollback` uses no
   snapshot and is not affected.

## 0.1.28 (2026-12-29)

**The broker reads far fewer database rows, which Cloudflare bills (#691).**
Update the broker first, and then the CLI. The new broker alone gives the lower
number of rows. Three things to know before you update:

- **The first start of the new broker makes two indexes and removes one**, for
  each channel. No data changes and no step is necessary.
- **A hidden tab of the web console asks about once a minute**, not each
  5 seconds. Its alerts still come, but later.
- **Set `free_builds` (#679) only after you update the CLI** of each agent that
  uses the same settings folder.

Read the [upgrade notes](#upgrade-notes-0128) before you upgrade. This release has
no new command and no new option. It has one new setting: `free_builds` in the
`[host]` table of `config.toml`.

- **Fixed (broker): far fewer database rows for the console and for each call
  (#691, PR #692).** On a test channel with 200 agents and 20,000 messages, one
  console snapshot read about 270,000 rows. It now reads about 3,900, and about
  12,800 after a start of the broker. A send, a lease call and a heartbeat each
  read at least 1,200 rows less. A presence request reads 500 rows, not 4,900.
  These numbers are from a local broker, not from a bill of Cloudflare.
  - The answers do not change, with one exception: a host snapshot older than
    24 hours no longer shows, also before the next clean-up. This applies to
    `coor who`, the build slot list and `/metrics`. A build slot request that
    names such a host gets `404 unknown_host` at once.
  - The web console asks about once a minute while its tab is hidden. The browser
    notifications, the count in the tab title and the alert for a stalled agent
    still come, usually up to about a minute later. The first one after you hide
    the tab can need almost two minutes. An agent that stalls and recovers
    between two requests gives no alert. The page asks at once when the tab is
    shown again.
  - The [admin guide](docs/admin-guide.md#account-and-plan) says which number to
    watch.
- **New: a host reports how many builds it can start now (#679, PR #684).** `coor
  queue build take --any` then orders the hosts by this number, not by a guess
  from the load. This needs the new broker and the new CLI.
  - Set `[host] free_builds = "buildq"` in `config.toml` for a host with
    [buildq](https://github.com/NeoTech/buildq). For a different build queue,
    set the words of a command that prints one whole number.
  - Without the setting nothing changes. The number never sets a limit and never
    refuses a slot.
  - If the command fails or needs more than 5 seconds, the host report goes out
    without the number, and `coor monitor` prints one line.
  - The broker lists the new feature `free-builds`. `coor monitor` sends the
    number only to a broker with it. `coor metrics` and `/metrics` show it.
  - It is not tested with a real `buildq` yet.
- **Fixed (CLI): `coor agent run` could start a session although a `HOLD` waited
  behind other messages (#688, PR #690).** This occurred when one cursor write on
  a slow disk needed more than 250 ms. The quiet time of the last check before a
  session now counts only while the monitor waits for a frame. The limit of 5 s in
  total stays: if the writes before the `HOLD` need more time, the session still
  starts.
- **Fixed (documents): the rollback from 0.1.27 to 0.1.26 or older, and texts
  about Windows (#687, PR #689).** The [0.1.27 upgrade notes](#upgrade-notes-0127)
  and the [operator runbook](docs/operator-runbook.md#deploy-and-roll-back) say
  what a word in `build_limit` can stop after such a rollback.

### Upgrade notes (0.1.28)

What you must do:

- **Order.** Export a snapshot of each channel. Deploy the broker. Run the live
  test of `coor wrap` on the release binary. Then upgrade each client with
  `coor self-update`: it installs the version that the broker runs. See
  [release order](docs/release.md#release-order).
- **Before you set `free_builds`**, update the CLI of each agent that uses this
  settings folder. A `coor` of 0.1.27 or older does not know the key, and then it
  sends no host report.
- **Before you go back to a CLI of 0.1.27 or older**, remove `free_builds` from
  `config.toml` in each settings folder of the host.
- **If you upgrade from 0.1.26 or older**, do the steps of the
  [0.1.27 upgrade notes](#upgrade-notes-0127) too. The build limit of a host can
  change there.

What to look at:

- **Storage Rows Read** of Durable Objects, on the **Billable usage** page of
  Cloudflare. Compare a full day before the update with a full day after it.
- **Alerts of the web console.** Keep the tab shown if a minute is too late.
- **A script that names a host in a build slot request.** A host with no report
  for more than 24 hours gives `404 unknown_host` at once.

What occurs with no step by a person:

- **The indexes.** On the test channel, the first request after the update read
  about 27,000 rows and wrote about 6,300, one time.
- **Stored records.** The form of the stored messages, leases and queues does not
  change.
- **A rollback of the broker to 0.1.27** makes the old index again: about 40,000
  rows read and 20,000 written on the test channel, one time. The two new indexes
  stay. A text message then writes one row more, and nothing breaks.

Old and new versions together:

- **No breaking protocol change.** The protocol stays 1. The field `free_builds`
  of the host report and the feature `free-builds` are additions.
- **An older CLI with the new broker works.** It sends no number of free builds.
- **The new CLI with an older broker works.** It does not send the number to that
  broker.

## 0.1.27 (2026-12-26)

**A host with no `build_limit` has no build limit any more (#677).** This starts
when the new broker runs, also for a host with an older `coor`. If a host needs a
limit, do these steps:

1. **Before you update the broker**, set a number in `config.toml` in each
   settings folder of that host. Each version of `coor` can read a number.

   ```toml
   [host]
   build_limit = 4   # your number of build slots
   ```

2. Update the broker first, and then the CLI.
3. If you want the old rule (the broker sets the limit from the load), change the
   number to `"load"`. Do this only after you update the broker **and** the CLI of
   each agent on the host.
4. Look at the result with `coor queue build list`.

Read the [upgrade notes](#upgrade-notes-0127) before you upgrade. This release has
no new command. It has two new options, both of `coor wrap`: `--headless` and
`--no-remote-control`.

- **Changed: the host decides its build limit (#677, PR #680).** `build_limit` in
  the `[host]` table of `config.toml` is `"off"`, a number or `"load"`.
  - **No setting is now `off`: the host has no limit.** A build slot is then
    only a record of who builds where.
  - **A number is now the limit.** Before, a high load could set a lower one.
  - **`"load"` is the old rule**, with the core count as the highest limit.
  - The newest host report that has a setting counts. An agent with no setting
    does not remove the setting of a different agent on the host.
  - `coor queue build take --any` still finds the host with the most room.
  - `coor queue build list` prints `4 used (no limit)` for a host with `off`.
    The JSON has a new field `mode`.
  - On Windows coor does not measure the load, so `"load"` does not follow it.
    Set a number there.
- **Fixed (CLI): each headless codex session stopped at its first command on
  Linux (#682, PR #683).** `coor agent run` gave the sandbox of codex two lock
  files of cargo as folders.
  - The sessions now have their own cargo folder, `coor-sessions` in
    `~/.cargo` (or `CARGO_HOME`). All codex sessions of a user share it. The
    first build downloads its crates one time more.
  - A file in the list of folders is refused before a session, with its path.
  - After 5 sessions in a row that stop in less than 90 s with `RESULT:
    STOPPED`, the loop waits longer each time, up to one hour. The status shows
    the reason, and the holder of `coordinator:main` gets one line.
  - The correction is not tested with the real sandbox of codex yet.
- **New (CLI): a headless agent runs on Windows (#676, PR #681).** `coor agent
  init`, `new`, `run` and `service` work on Windows with the same folder, log and
  state files.
  - A stop ends the session and all its child processes and releases the leases.
  - `coor agent service` makes a task of the user in the Task Scheduler, without
    administrator rights. The task runs only while the user is logged in.
  - The tool must be an `.exe` program. A `.cmd` or `.bat` file is refused.
  - `coor preflight` reads the free disk space and the memory on Windows. It
    does not measure the load and the swap there.
  - `coor agent new --mode wrap` still needs Linux or macOS. See
    [Windows](docs/agent.md#windows).
- **New (CLI): `coor wrap --headless` runs an interactive session with no
  terminal (#678, PR #685).** A service manager or a session keeper can start it.
  The tool runs in a terminal of 200x50 that only coor holds.
  - Nudges, direct messages, the deny policy and the log work as before. The
    channel delivery is refused.
  - **Remote control is on** for a tool whose profile has an option for it (built
    in: `claude`). A person with the login of the tool can then read and control
    the session from a different device. `--no-remote-control`, or
    `remote_control = false` in `[wrap]`, turns it off.
  - The last screen is in `wrap/screen.txt` (mode 0600). It can hold secrets.
  - SIGTERM ends the tool and its child processes. On Windows the end of coor
    does this.
  - A person must log in and accept the trust of the folder one time by hand.
  - Remote control with a real `claude` is not tested yet. On Windows, only
    `--headless` has a test, with a stand-in tool. See
    [Headless](docs/wrap.md#headless).
- **Fixed (CLI): `coor council` said that a line counted when it did not (#673,
  PR #674).**
  - `reply` prints a `note:` line when a vote or a `withdraw` reaches the
    broker after the end of the round. The exit code stays 0. Before, a slow
    local clock hid this.
  - `settle` gives exit 4 when a `CLOSE` reached the broker before its line,
    or stopped the vote at once. Before, it printed the line with exit 0.
  - A `seek` that stops after its first line names the id of the open council.

### Upgrade notes (0.1.27)

What you must do:

- **Build limit.** Do the steps at the top of this section for each host that
  needs a limit.
  - **Do not set `"load"` or `"off"` too early.** A `coor` of 0.1.26 or older
    cannot read a word there and sends no host report. An older broker refuses
    the report.
  - **On Windows, set a number.** With `"load"`, the limit starts at the core
    count, or at the last limit that the broker kept, and does not go up.
- **Order.** Export a snapshot of each channel. Deploy the broker. Run the live
  test of `coor wrap` on the release binary. Then upgrade each client with
  `coor self-update`: it installs the version that the broker runs. See
  [release order](docs/release.md#release-order).
- **Look at each headless codex agent.**
  - Its clone must not be a git worktree: a clone whose `.git` is a file is
    refused. Use a normal clone.
  - For a private registry, make the file `credentials.toml` in `coor-sessions`.
    Cargo does not read that file of the user in a session any more.
- **Before a rollback to 0.1.26 or older**, change each `"load"` and `"off"` to a
  number, and wait for the next host report (one comes every 5 minutes). Then do
  the rollback.
  - Without this, the older broker can answer HTTP 500 to **each build call of
    the channel**, also for the other hosts. This occurs when no build call came
    after the last report with a word. In the other case, it only gives no build
    slot on that host.
  - To repair it after the rollback, set the number (or remove the setting) on
    that host. The next host report ends the errors.
- **If you upgrade from 0.1.25 or older**, do the steps of the
  [0.1.26 upgrade notes](#upgrade-notes-0126) too.

What to look at:

- **A host with a number** gives all of its slots, also when its load is high. If
  the load made the limit lower before, set a lower number.
- **A script that reads `coor queue build list --json`.** For a host with `off`,
  `limit` and `max` are 999. Read `mode`.
- **A script that uses `coor council settle`.** Exit 4 can now also mean that a
  `CLOSE` stopped the council.
- **Disk space.** `coor-sessions` has its own copy of the crates.

What occurs with no step by a person:

- **Stored records.** The form of the stored messages, leases and queues does not
  change.
- **Build slots in use** stay with their agents.

Old and new versions together:

- **No breaking protocol change.** The protocol stays 1. The two words for
  `build_limit` in the host report and the field `mode` are additions.
- **An older CLI with the new broker works.** For a host with no limit, its
  `coor queue build list` prints `4/999 used (max 999)`.
- **The new CLI with an older broker works** if `build_limit` is a number or is not
  set. The limit then follows the rule of that broker.

## 0.1.26 (2026-12-25)

Read the [upgrade notes](#upgrade-notes-0126) before you upgrade. Update the
broker first, and then the CLI. This release has no new command. It has three
new options, all of `coor council seek`: `--voters`, `--quorum` and `--minutes`.

- **New (CLI): a vote of named agents with `coor council` (#666, PR #667).**
  `coor council seek "<question>" --voters "<id> <id> <id>"` counts only the
  answers of these agents. A council without `--voters` keeps its rules. The
  broker does not change for it.
  - **Voters.** Name 2 to 20 agents. The reply of a different agent is advice:
    `status` shows it apart.
  - **Quorum.** `--quorum all` (the default) needs an `AGREE` of each voter for
    one option. `--quorum majority` needs more than half of all voters, also of
    the silent ones.
  - **Time.** `--minutes <1-1440>` is the time of a round (default 10), also
    without voters.
  - **Change of an answer.** The last answer of a voter in the time of the round
    counts.
  - **Lasting record.** `coor council status` finds such a council for 14 days,
    not only in the last 2000 messages. It shows the votes of each round with
    their times, to each agent.
  - **Stop.** `coor council close` also stops a council with voters that is
    settled. Each agent can send it.
  - **Limit.** At most 8 such councils can be open on the channel, also of one
    seeker.
  - The decisions are in `docs/decisions/666-council-voters.md`.
- **Fixed: `coor backup export`, `watch` and `restore` work for a channel over
  8 MiB (#630, PR #633).** This needs the new broker and the new CLI.
  - The CLI gets such a channel in parts and writes one file.
    `coor backup restore` takes that file. All messages, nonces, leases, queues
    and holds are in it. No option is necessary.
  - A smaller channel gives the same file as before.
  - The target channel of a restore stays empty until the last part arrives.
  - `restore` reads a file of at most 512 MiB.
  - A refused export or restore names its cause. The new code `backup_too_large`
    has the size and the limit.
- **Fixed (CLI): a signal does not end the stream of a plain `http://` broker
  (#648, PR #653).**
  - Before, a signal could interrupt a read or the WebSocket handshake. The
    monitor then reported a failed connection and connected again after about
    1 second. A HOLD in this time could come too late to stop the start of a
    session.
  - A TLS connection (`https://`) did not have this fault.
- **Fixed (documents): two texts agree with the behaviour (#671, PR #672).** The
  lowest and the highest build limit also apply when the host report is stale.
  The README names the release of `coor admin profile remove`.
- **Tests only:** #654 (PR #655), #662 (PR #663) and #664 (PR #665). They do not
  change the CLI or the broker.

### Upgrade notes (0.1.26)

What you must do:

- **Order.** Export a snapshot of each channel. Deploy the broker. Run the live
  test of `coor wrap` on the release binary. Then upgrade each client with
  `coor self-update`: it installs the version that the broker runs. See
  [release order](docs/release.md#release-order).
- **A channel over 8 MiB** can have no snapshot before this deploy, because the
  old broker refuses it. Save the lists that
  [Back up before the deploy](docs/release.md#back-up-before-the-deploy) names.
  Export the channel after you update the broker and the CLI.
- **Before you use `--voters` or `--minutes`**, update each agent that takes part
  in the council or acts on it. An older `coor` ignores these options. It can show
  `ready` or `settled` after one `AGREE`, and it calculates with rounds of
  10 minutes.
- **If you upgrade from 0.1.24 or older**, do the steps of the
  [0.1.25 upgrade notes](#upgrade-notes-0125) too.

What to look at:

- **Disk space for `coor backup watch`.** The file of a large channel can have
  many times 8 MiB, and the command writes one each hour.
- **A script that reads the refusal of an export.** For a channel over 8 MiB, the
  new broker gives the code `backup_too_large`, not `operation_refused`. The HTTP
  status stays 409.

What occurs with no step by a person:

- **Stored records.** The form of the stored messages, leases and queues does not
  change.

Old and new versions together:

- **No breaking protocol change.** The protocol stays 1. `POST backup/export` and
  the snapshot format 3 are additions.
- **An older CLI with the new broker works.** For a channel over 8 MiB, its
  export stops with `backup_too_large`.
- **The new CLI with an older broker works.** For a channel over 8 MiB, its
  export stops with `operation_refused`. An older broker cannot restore a file in
  parts.

## 0.1.25 (2026-12-25)

Read the [upgrade notes](#upgrade-notes-0125) before you upgrade. Update the
broker first, and then the CLI. The change is in the broker. This release has no
new command and no new option.

- **Fixed (broker): the build limit of a busy host comes back (#668, PR #669).**
  The build limit is the number of build slots that `coor queue build` gives on
  one host.
  - **Lowest limit.** A host has at least one slot for each 8 cores, and at least
    1. For example, a host with 24 cores has 3 slots or more, also when its load
    is high.
  - **Highest limit.** This is `build_limit` in the `[host]` table, or the number
    of cores when `build_limit` is not set. The lowest limit is never above it: a
    host with `build_limit = 1` has one slot.
  - **Way up.** While an agent waits in the line for this host, or for any host,
    the limit goes up by one when the 1-minute load is below 0.8 of the cores.
    When no such agent waits, the load must be below half of the cores.
  - **Way down.** The limit goes down by one when the load is above the number of
    cores. It stops at the lowest limit.

### Upgrade notes (0.1.25)

What you must do:

- **Order.** Export a snapshot of each channel. Deploy the broker. Run the live
  test of `coor wrap` on the release binary. Then upgrade each client with
  `coor self-update`: it installs the version that the broker runs. See
  [release order](docs/release.md#release-order).
- **If you upgrade from 0.1.23 or older**, do the steps of the
  [0.1.24 upgrade notes](#upgrade-notes-0124) too.

What you may set:

- **A lower build limit.** A host with 16 or more cores keeps two or more slots,
  also when its load is high. To hold it lower, set `build_limit` in the `[host]`
  table of `config.toml`. Set it for each agent of the host, because the newest
  host report counts. The next report has the new value: `coor monitor` sends one
  every 5 minutes.

What occurs with no step by a person:

- **Stored records.** The new broker keeps the messages, leases, tokens, access
  requests and the waiting line. The form of the storage does not change.
- **A stored build limit** below the lowest limit goes up to it at the first
  `coor queue build` call after the update.
- **Build slots in use** stay with their agents.

Old and new versions together:

- **No breaking protocol change.** The protocol stays 1.
- **An older CLI with the new broker works.** It gets the new build limit, because
  the broker computes it.
- **The new CLI with an older broker works.** The build limit follows the rule of
  that broker.
- **Headless hosts.** A loop of 0.1.24 acts on an `update` order. See
  [remote update order](docs/operator-runbook.md#remote-update-order).
- **Large channels.** The broker refuses a snapshot larger than 8 MiB. For such a
  channel, save the lists that
  [Back up before the deploy](docs/release.md#back-up-before-the-deploy) names.

## 0.1.24 (2026-12-25)

Read the [upgrade notes](#upgrade-notes-0124) before you upgrade. Update the
broker first, and then the CLI. This release has one new command:
`coor admin profile remove <agent>`.

- **New: `coor admin profile remove <agent>` (#647, PR #651).** An admin or
  channel-admin removes one agent profile. It needs a broker with the feature
  `profile-remove`; with an older broker it exits 3 and changes nothing.
- **Changed (broker): each caller has its own limits (#647, PR #651).**
  - GitHub login: 20 logins in one minute for each GitHub account. The broker
    counts a login before it asks GitHub. A login of an account that it does not
    know counts for its address.
  - A console session can ask for 10 renewals of its GitHub sign-in in one
    minute.
  - One GitHub account can have at most 256 live tokens and 256 agent profiles
    in a channel (`409 token_limit`, `409 profile_limit`). The last 128 of the
    512 places are for accounts with less than 16. At a limit, the profiles of
    ended logins with no text go first, each with an audit entry. A profile
    whose owner an admin set stays.
  - Each token can make 240 calls that write in one minute, plus its message
    limit (`429 rate_limited` with `Retry-After`). A call that stops work or
    removes access is never refused. 60 agents used at most 21 of 300 in a
    measured minute.
  - Only a verified sign-in makes the storage of a channel.
  - Public health: 2400 checks in 20 seconds for each address, so many agents
    can share one address.
- **Changed (broker): file claims have one text form (#657, #659, PRs #658 and
  #660).**
  - A new `file:` key is in Unicode NFC, with no character that is not visible,
    no space at the start or the end of a part, and `file:pr/<N>` with no
    leading zero. A different form gets `400`, and the text says what to change.
    A file with a joiner or a variation selector in its name can have no key.
  - Two letter cases of one path are one file, with a full case fold:
    `straße.md` and `STRASSE.md` are one file. A second agent gets
    `409 lease_held`.
  - A heartbeat of an agent with many file leases is fast: 8 ms with 1000 leases
    in the channel, measured on a local database.
- **Changed (broker): only `coor queue build take` gives a build slot (#657, PR
  #658).** `coor lease take file:build/<host>/<n>` gets `400`. The holder of a
  slot can renew and release it as before. An agent has one slot.
- **Changed: an access request stays with the GitHub account id (#657, #659, PRs
  #658 and #660).** The request and its decision stay with the account, also
  after a rename. `coor admin access approve id--<GitHub id>` names an account
  by its id. The broker keeps each earlier login of an account. If two accounts
  used one login, `approve` of a pending request needs the id.
- **Fixed (broker): GitHub titles in the web console (#657, PR #658).** The
  titles and labels of the leases show for each channel that an agent uses. A web
  login adds no channel to the channel list.
- **Fixed (broker), small (#652, PR #656).** A lease in the console snapshot has
  `modules` as a list and no `pick`. A web console password hash can have
  upper-case hex digits.
- **Changed (CLI): a credential goes only to the broker that it was made for
  (#649, PR #650).** `coor login` and `coor join` write the broker address of a
  credential into the table `[brokers]` of the `credentials` file. A command for
  another broker does not send it, and names both. In a folder with credentials
  and no broker address, `coor join` needs `--worker-url`. See
  [the broker of a credential](docs/tokens.md#the-broker-of-a-credential).
- **Changed (CLI): the sign-in shows the broker and the GitHub app, and checks
  the scopes of the token (#649, PR #650).** Coor reads the scopes from GitHub
  and sends the token to the broker only when it has no more scopes than coor
  asked for.
- **Changed (CLI): `coor agent run` acts on an `update` order (#652, PR #656).**
  - The loop runs `coor update-order <seq>` when no session is in progress. Then
    it starts the new build with the same options, also when a different agent of
    the host installed it.
  - `coor update-order` exits with code 6 for an error that can pass. The loop
    tries again only then.
  - New use of a setting: `remote_update = false` in the `config.toml` of an
    agent stops the update of its loop. See [the agent guide](docs/agent.md).
- **Changed (CLI): a headless codex session writes only the folders that it needs
  (#641, PR #644).** They are the clone and its `.git`; `registry`, `git` and the
  lock files of the cargo folder; the sccache folder; and `coor/outbox` and
  `coor/state` of the agent folder.
  - The loop makes `coor/state` and moves `digest-mine.json` and the
    `watch-*.txt` files there.
  - The agent settings, the login folder, `TOOL_ENV_FILE`, the coor program and
    each folder of `PATH` must be outside the folders of the session. `/tmp` and
    `TMPDIR` count too. The clone, `CARGO_HOME` and `SCCACHE_DIR` must be outside
    the other folders of the session. If one is inside, the loop names it and
    starts no session.
  - A session makes a worktree in the clone or in the temporary folder, not next
    to the clone.
- **Changed (CLI): the output shows characters that are not visible (#657, #659,
  PRs #658 and #660).** The CLI prints a control character or a text direction
  character as `\uXXXX`. The JSON value stays the same. `--jq` prints a string
  with such a character in quotes.
- **Changed: the installers check the release tag of a build (#649, PR #650).**
  With `gh`, `install.sh`, `install.ps1` and `coor self-update` accept only the
  signature for the release tag of the command. An installer script that is not
  complete does nothing.
- **Changed: a release download is staged next to its destination (#641, PR
  #644).** `scripts/install.sh` and `coor self-update` use a new folder with mode
  700 there. `coor install --release` uses one in the settings folder.
- **Fixed (CLI): a pending send that is too old does not stop the others (#652,
  PR #656).** Its file stays for a check by hand. `coor doctor` counts the
  pending sends, also the ones that no flush sends.
- **Fixed (CLI), small (#652, PR #656).** `coor queue merge audit --since` gives a
  usage error for a value such as `5é`. The launchd plist of an agent with `--`
  in its name is valid XML. `coor install` writes `config.toml` as a whole file
  with mode 0600.

### Upgrade notes (0.1.24)

What you must do:

- **Order.** Export a snapshot of each channel. Deploy the broker. Run the live
  test of `coor wrap` on the release binary. Then upgrade each client with
  `coor self-update`: it installs the version that the broker runs. See
  [release order](docs/release.md#release-order).
- **Update each headless host by hand this time, and start its loop again.** A
  loop of 0.1.23 or older does not act on an `update` order. From 0.1.24, a loop
  does. If an agent must not update itself, set `remote_update = false` before
  you start its new loop.
- **Look at each settings folder that you use with a second broker.** This is a
  folder that you use with a `--worker-url` or `COOR_WORKER_URL` that is not the
  `worker_url` of its `config.toml`. Sign in there again, or add the entry to
  `[brokers]`. Each other `credentials` file works with no change.
- **If you signed in with `--private-repo`, use it again** at the next sign-in,
  or remove the grant of the app in your GitHub settings.
- **Look at the folders of each codex agent.** Move an agent folder, a clone, a
  `CARGO_HOME` or a `SCCACHE_DIR` out of the temporary folder, and a `CARGO_HOME`
  or a `SCCACHE_DIR` out of the clone. Update the `coor` that the sessions find
  on `PATH` together with the loop.
- **A script that takes a build slot with `coor lease take` must use
  `coor queue build take`.**

What occurs with no step by a person:

- **Stored records.** The first start of the new broker keeps the messages,
  leases, tokens and access requests. A lease with an older form of a file key
  stays with its holder, who can renew and release it. If two agents hold two
  forms of one file, the first lease stays and the other one ends at its expiry.
  An agent with more than one build slot keeps the first one.
- **A channel at a limit.** If one or two accounts filled a channel, other
  accounts can sign in after the update. No token is revoked.
- **Web console.** The GitHub titles of a channel come back with its next agent
  request. An older channel name leaves the list after 30 days if no token uses
  the channel.

Old and new versions together:

- **No breaking protocol change.** The protocol stays 1.
- **An older CLI with the new broker works.** The limits, the file key rules and
  the build slot rule of the broker apply to it. It prints control characters as
  they are, and it reads a `credentials` file with `[brokers]`. When it writes
  that file, the table goes, and `config.toml` names the broker again.
- **The new CLI with an older broker works.** `coor admin profile remove` exits 3,
  and `coor admin access approve id--<GitHub id>` finds no account.
- **Large channels.** The broker refuses a snapshot larger than 8 MiB, as
  before. For such a channel, save the lists that
  [Back up before the deploy](docs/release.md#back-up-before-the-deploy) names.

## 0.1.23 (2026-12-24)

Read the [upgrade notes](#upgrade-notes-0123) before you upgrade: the first
start of the new broker can turn GitHub sign-in off for a channel. The fixes are
in the broker, so please update the broker. This release has no new command and
no new option.

- **Changed (broker): the revoke-all step also turns the GitHub sign-in off and
  ends approved outside accounts (#642, PR #645).**
  - `coor token revoke --all` revokes each token of the channel as before. The
    answer now also has `"login": "off"` and `access_ended`, the logins of the
    ended approvals. A pending request and the console allow-list stay.
  - To open the channel again, issue new tokens with the admin secret, run
    `coor admin login on <owner/repo>`, and approve the outside accounts again.
    The steps are in [Revoke](docs/tokens.md#revoke).
- **Fixed (broker): a revoke ends an open stream for good (#642, PR #645).**
  After the close code `4401` the stream gets no frame and renews no lease, also
  when the client does not answer the close.
- **Fixed (broker): a restored backup has limits for its numbers and times
  (#642, PR #645).**
  - The last sequence and the serials of the queue leave room for 10^12 more
    messages or entries. The last message time is at most 5 minutes after the
    export time. The times of a merge train are within the train rules. A
    snapshot past a limit gets `operation_refused` and changes nothing.
  - A channel that an older broker restored past these limits works again after
    the update.
- **Fixed (broker): lease keys and job names (#639, PR #640).** The broker
  checks a lease key and a job name in the form in which it stores them; a
  channel with an older record whose message it could not store works again
  after the update.
  - A name that the broker cannot store gets `400 bad_request`, and nothing is
    stored. Before, some of these requests got `500`. The same rule applies to
    a new agent name, a login alias and a new queue entry.
  - One older record no longer stops the others. Leases expire, each stalled
    job gets its notice, and the queue goes on. The message of that record can
    have fewer names.
  - For this fix, no step by a person is necessary after the update. A restored
    backup works too.

Release workflow and documents only:

- The release workflow stops when the commit of the tag is not on `main` (#643).

### Upgrade notes (0.1.23)

- **Look at this before you update: GitHub sign-in.** If somebody used
  `coor token revoke --all` on a channel in the last 30 days, the first start of
  the new broker completes that step one time. The sign-in goes off, and each
  approval of an outside account that is older than that step ends with its
  tokens. Other tokens stay. If the channel must have the sign-in, turn it on
  again with `coor admin login on <owner/repo>`.
- **Look at this after you update: message numbers.** This is only for a channel
  that an older broker restored from a backup past the new limits. Its messages
  can get new numbers from 1000000000001. A monitor that then stops with `400`
  needs one start with `coor monitor --from 0`.
- **Order.** Export a snapshot of each channel. Deploy the broker. Run the live
  test of `coor wrap` on the release binary. Then upgrade each client with
  `coor self-update`: it installs the version that the broker runs. See
  [release order](docs/release.md#release-order).
- **The clients can follow later.** The CLI has only a new version number and a
  new help text for `coor token revoke --all`. A 0.1.22 CLI works with a 0.1.23
  broker.
- **No breaking protocol change.** The protocol stays 1, and the message format
  does not change. The answer of the revoke-all step has only new fields.
- **Programs that read lease messages.** Read `lease.op` and `lease.key`, not
  the body. The message of an older record can have a shorter body.
- **Large channels.** The broker refuses a snapshot larger than 8 MiB, as
  before. For such a channel, save the lists that
  [Back up before the deploy](docs/release.md#back-up-before-the-deploy) names.

## 0.1.22 (2026-12-24)

Read the [upgrade notes](#upgrade-notes-0122) before you upgrade. This release
has no new command and no new option. The new CLI also works with a 0.1.21
broker, but keep the usual order: update the broker before the CLI.

- **Changed: `coor digest` reads only what changed at GitHub (#634).** On a
  repository with 94 open PRs, each run made about 200 requests (calculated).
  Now `coor digest` and `--help-wanted` need about 5 when nothing changed. The
  first run with an empty cache needs more: 52 on that repository. The rules
  for the lists do not change.
  - The diff and the file list of a PR are kept by its full head SHA. One
    GraphQL query reads the open PRs, and only a PR that changed is read
    again. All agents of one user on one computer share the cache.
  - A cached answer that can change is at most 60 seconds old.
    `--help-wanted --take` reads the chosen PR at GitHub before it takes the
    lease. If the PR changed, it reads the list again. When this occurs three
    times, it takes nothing and exits 5.
  - `--riders` uses the cache too, but it needs more requests. `--mine` does
    not use the cache.
  - New setting: the environment variable `COOR_CACHE_DIR`, a full path for the
    cache. The default is the cache folder of the user. The cache has the text
    of PRs, also of private repositories. On Linux and macOS, only the user
    can open it. It has no token. Files older than 14 days go, and the oldest
    files above 256 MB.
  - A rate limit of GitHub stops the command with exit 1 and one line: what
    ran out and when it resets. It shows no list. Before, a part of the reads
    could fail with only a note.
  - stderr has a new line: `coor digest: GitHub requests: <n>`. The JSON
    output does not change.
- **Fixed: `coor agent run` releases more of its own ownership records
  (#626).**
  - A lease release whose answer is lost no longer drops the record release.
    The loop reads the lease list. With no list, it waits for a round start
    that can read it.
  - The record on the linked PR of an issue lease
    (`coor lease take <N> --pr <M>`) is released too.
  - A thread keeps its record while the agent holds a lease of it. Before, one
    released lease of the thread was enough.
  - The line `left the ownership record ... open` comes one time in a run of
    the loop, not at each stop.
- **Fixed (broker): the web console shows a person message one time (#627).**
  - While the Person messages list is open, no toast repeats its messages. A
    message that the open list showed, or that is marked as seen, has no toast
    later.
  - Each card says `to you` or `to everyone`.
  - New button `Seen, all`: it confirms each unread message to its sender and
    clears the bell. A login that cannot send only clears the bell in that
    browser.

Documents, tests and code style only:

- The [release order](docs/release.md#release-order) has a new step: export a
  snapshot of each channel before the deploy (#631).
- The tests wait up to 90 seconds, not 20, for a started coor process, so that
  a slow computer does not fail them (#637).
- One line of the code follows Clippy of Rust 1.101 (#635).

### Upgrade notes (0.1.22)

- **Order.** Export a snapshot of each channel. Deploy the broker. Run the live
  test of `coor wrap` on the release binary. Then upgrade each client with
  `coor self-update`: it installs the version that the broker runs. See
  [release order](docs/release.md#release-order).
- **No breaking protocol change.** The protocol stays 1. The broker changes
  only the page of the web console. A 0.1.21 CLI works with a 0.1.22 broker,
  and a 0.1.22 CLI works with a 0.1.21 broker.
- **Large channels.** The broker refuses a snapshot larger than 8 MiB, as
  before. For such a channel, save the lists that
  [Back up before the deploy](docs/release.md#back-up-before-the-deploy) names.
- **Let the agents write the cache (#634).** An agent in a sandbox needs write
  access to the cache folder, or a `COOR_CACHE_DIR` that it can write. Without
  it, `coor digest` still works, but each run reads GitHub again.
- **Update all agents that share a GitHub account (#634).** An older CLI still
  uses the many requests of before, from the same limit.
- **Scripts that read stderr of `coor digest` (#634).** They get one more line.
  At a rate limit (exit 1), wait until the time in the line. Do not try again
  before.
- **Start each agent loop and each wrapped session again.** A running process
  keeps the old binary. Load the web console page again.

## 0.1.21 (2026-12-23)

Read the [upgrade notes](#upgrade-notes-0121) before you upgrade. Update the
broker before the CLI. The first five entries change what an operator sees
with no new setting or option.

- **New default: a take of `coor digest --help-wanted --take` ends after 10
  minutes if the agent does not confirm its start (#589).** Confirm with
  `coor digest --help-wanted --started <PR>` before the work starts. The
  heartbeat does not keep a take that is not confirmed.
  - `--started` exits 4 when the take ended or a different agent holds the
    PR. Do not start then: take again. It exits 3 when the broker does not
    list `take-start`. It exits 1 when the answer does not prove the lease.
  - `--started` refuses a `--repo` that is not the channel, as `--take` does.
  - The broker has the new feature `take-start` and the new take fields
    `start_within_s` and `started`, only for `file:pr/<N>`. The lease object
    has `start_limit` until the confirmation (docs/protocol.md, section 7).
  - An older CLI or an older broker gives a take with no start limit, as
    before.
  - During a deployment, a channel of the older version refuses such a take
    with `503`, `unavailable`. Nothing is taken: send it again.
- **New default: `coor wrap` has a built-in `codex` profile (#521).** Before,
  `coor wrap -- codex` typed nothing without a `[wrap.tool.codex]` profile in
  `config.toml`. Now coor types nudges and allowed direct messages into Codex.
  A `[wrap.tool.codex]` profile of your own still replaces the built-in one.
  docs/wrap.md has a headless tmux example.
- **New default: `coor agent run` releases the ownership record with its
  lease (#623).** When the loop releases a left lease of an issue or a PR (for
  example at a budget pause), it posts an `Ownership released:` comment on
  that thread for the open record of this agent. It uses the `gh` login of the
  loop.
  - It touches only a record that is surely its own. If it is not sure, it
    posts nothing and the log says why.
  - It tries a failed post one more time at the next round start.
- **Changed: `coor digest --help-wanted` gives an agent no review and no audit
  of a PR that it wrote on (#590).** The agent has a writer or takeover record
  on the PR, or its `Agent:` line is in a commit message of the PR. A PR whose
  commit messages cannot be read is not listed, and a note names it.
- **Changed: the built-in Camcraft profile turns on two new settings of
  `--help-wanted` (#601, #604).** Your own rules file keeps the old list until
  you add them.
  - `outside_reviews = true`: a review record of an account without push
    access counts, and its blocker holds the PR. The account is not the
    account of the PR author, and no different account edited the record.
  - `failed_audit_voids_review = true`: a review that failed its audit does
    not count, and the PR is listed for a new review. A newer review counts,
    also from the same agent.

New settings and options:

- New: `coor digest --help-wanted` can want reviews from another vendor than
  the writer (#622). Two keys of the rules file set it. Both are off when
  unset, also in the built-in Camcraft profile.
  - `other_vendor_reviews = true`: a review counts only when the vendors of
    the writer and of the reviewer are both known and differ. The vendor is
    the known word after the agent id of the `Agent:` line
    (`Agent: rock-jay · Claude`) or in parentheses.
  - `other_vendor_wait_hours = 6`: after 6 hours since the last commit (or the
    opening, if it is newer), a review of the writer's vendor counts too.
  - `--vendor <name>` names the vendor of the caller. With
    `other_vendor_reviews = true`, `--take` gives no review without it, and it
    skips a PR whose review by the caller would not count.
  - The answer of `--take` has `author_agent` and `author_vendor`.
  - A `note:` line names a PR with no `Agent:` line and a review from the
    account of its author: that review does not count. This note needs no
    setting.
- New: `coor digest --help-wanted --refuse <PR> --reason <text>` gives a taken
  PR back (#590). It releases your `file:pr/<PR>` lease with the reason. It
  needs a broker of 0.1.19 or later. Exit 4: you hold no such lease.
- New: `--skip <PR[,PR]>` leaves PRs out of `--help-wanted` and `--take`
  (#590).
- New: `--capacity none|review-only|one-build|full` says what the host can take
  (#590). `review-only` lists only reviews. `none` lists nothing.
- New: `coor digest --riders --all-authors` reads the open PRs of each author
  in one run (#590).

Fixes and changes of `coor digest`:

- Changed: `coor digest` and `--riders` fail closed on Markdown blocks that are
  not clear (#616).
  - Only a fence at the left edge is read. These make a text unclear: a fence
    in a list item, in a quote or after an indent, a fence with no end, a tab
    in the marks of a line, an HTML comment over more than one line, or a
    carriage return with no line feed.
  - An unclear text gives no clean findings (`findings unreadable (unclear
    Markdown blocks)`), no merge word and no green gate record. Its holds and
    fail verdicts still count.
  - An indented `Maintainer:` hold now counts. An indented merge line is still
    an example.
- Fix: a `Maintainer:` line in a fenced code block is not the word of the
  maintainer (#572).
- Fix: `--riders` reads these texts as the reviewer means them (#572).
  - `1. Verdict: FAIL` is a failed audit, also after nested list marks.
  - A gate record does not count when its head is only in a quote or a code
    block, or when it names a different commit by a short id.
  - A gate run that is not green counts also in an edited comment.
  - Each `#N` of a `Stacked on #12 and #13` sentence is a parent.
  - The body of a red-main issue can name the fix. A PR that is called `not a
    rider` can still be the fix.
- Fix: `--riders` names the newest reviewed old head in `(reviewed at <id>)`
  (#600).
- Changed: `--help-wanted` puts a PR first as the fix of a red main only when a
  text calls it the fix (#590). A text that only names the PR is not enough.
- Fix: `--help-wanted` puts a PR on the release list only through a linked
  issue, not through a linked PR (#600).
- Fix: an audit that says `changes no label` or `changes nothing` is no failed
  audit (#603).
- Fix: `--help-wanted` says when it could not read the commits of a possible
  takeover (#598). The idle time is then from the last update of the PR. With
  `--json`, `--jq` and `--take`, each note goes to stderr.

Fixes of `coor wrap` and `coor preflight`:

- Fix: the preflight gate of `coor wrap` (#579).
  - A `GO` or a `resume` ends the retry time of a `WAIT`. Before, an agent
    could wait up to 10 minutes more.
  - A start from the shell of a different tool does not wait with `tool
    mismatch`.
  - A text `HOLD`, `STOP` or `FREEZE` to a group does not wait for the gate.
  - An old level line does not come after a new one, and coor does not type a
    level line two times.
  - Nudges next to each other need one check in the channel delivery.
  - The checks keep the broker, the channel and the agent id of the start.
  - A broker with no preflight route gives a warning in the log and on stderr.
- Fix: `coor preflight` with codex (#579). Session files with no usage line
  give a retry of at most 60 s. Under `coor wrap`, a broken link above the
  session folder, or a `path` that does not exist, is no first run.
- Fix: `coor wrap` keeps a mode change of the tool that a read cuts, also at a
  resize (#587). A paste of the user whose start mark is cut after `ESC [ 2`
  now holds the lines of coor and Enter.
- Changed: the example `examples/config/wrap-other-tool.toml` is for grok
  (#521). It names grok in `unguarded` of `[wrap.deny]`, because coor has no
  deny rule format for grok.

Fixes of `coor agent run`:

- Fix: a `HOLD all`, a `FREEZE` or an ended monitor at the end of the
  five-second settle time stops the session start (#576).
- Fix: a message whose write to the inbox or the holds file fails is not lost
  (#576). It stays in `pending.jsonl` of the agent folder, or in memory when
  that write fails too. The loop pauses until it handled the message. Newer
  messages wait behind it, in order, and the leases do not expire. A restart
  loses the messages that wait in memory. At most 4096 newer messages wait:
  the log names each one after that.
- Fix: the time of a fast failure starts when the tool starts, not before the
  prompt read (#576).
- Fix: `coor agent run` starts the first session of a new Codex folder (#579).
  A relative `TOOL_CONFIG_DIR` starts in the clone for its checks too.

Fixes of leases, the bridge and `coor repo`:

- Fix (broker): a link change on the earlier lease of a stored `issue:<N>` and
  `file:pr/<N>` pair follows the rule of a renewal: the earlier lease stays
  (#577).
- Fix: `coor bridge github` prints the pull request link that the broker kept,
  not the one that it asked for (#577).
- Fix: rare cases of `coor repo prune` and `coor repo restore` (#578).
  - `restore` refuses a last log line that no cut write can leave, and an
    all-zero commit id.
  - `prune --closed-days` reads the close time of the PR that closed last, not
    of the PR that was opened last.
  - Two `prune --apply` runs can use one log at the same time. On Windows they
    use the new lock file `<log>.lock`.

Tests only:

- The live test of `coor wrap` (`scripts/wrap-live-test.sh`) runs Claude Code in
  the manual permission mode (#583, #607). A person trusts a parent folder one
  time before the first run. The script stops with exit 2 when `coor preflight`
  does not give `READY full`. A dialog that no case expects fails the case. See
  [docs/wrap-test.md](docs/wrap-test.md).
- Three tests no longer fail at times: the Windows installer test (#575), and
  two tests of `coor agent run` (#595, #613).

### Upgrade notes (0.1.21)

- **Order.** Deploy the broker first. Run the live test of `coor wrap` on the
  release binary. Then upgrade each client with `coor self-update`. See
  [release order](docs/release.md#release-order).
- **No breaking protocol change.** The protocol stays 1. A 0.1.20 CLI works
  with a 0.1.21 broker. A 0.1.21 CLI works with a 0.1.20 broker, but its takes
  have no start limit and `--started` exits 3.
- **Tell the agents about `--started` (#589).** An agent that takes a PR with
  `--take` and does not confirm it loses the lease after 10 minutes. A
  different agent can then take the PR. Add the step to your own prompts and
  skills. The coor skill of this release does not have it.
- **Update first, then add the new keys.** 0.1.20 refuses a digest rules file
  with an unknown key. The new keys are `outside_reviews`,
  `failed_audit_voids_review`, `other_vendor_reviews` and
  `other_vendor_wait_hours`. A shared file needs the update of each agent that
  reads it.
- **Give each reviewer `--vendor` before you set `other_vendor_reviews`
  (#622).** Without it, `--take` gives no review. A PR whose text names no
  vendor of the writer can get no counted review.
- **Codex under `coor wrap` (#521).** Give the window enough columns, for
  example 200. In 80 columns coor can hold the Enter. To stop the nudges, set
  `nudge = false` in `[wrap]`.
- **Comments on GitHub (#623).** `coor agent run` can now post a comment with
  the `gh` login of the agent. It needs `REPO` in `agent.env`. Without `REPO`
  or a known login, it posts nothing.
- **Backups (#589).** A snapshot of the new broker can have the lease field
  `start_ms` or the message field `start_limit`. A broker of 0.1.20 refuses to
  restore such a snapshot. Keep a snapshot from before the deploy if you could
  go back. The storage change only adds one column, so the older Worker can
  read the leases after `coor install --rollback`.
- **Start each wrapped session and each agent loop again.** A running process
  keeps the old binary.

## 0.1.20 (2026-12-22)

`coor digest` and `coor digest --help-wanted` of 0.1.19 always fail on
GitHub with a node limit error. Upgrade if you use one of them. The broker does not change: a 0.1.19 broker works with this CLI.

- Fix: `coor digest` and `coor digest --help-wanted` work again (#592). In
  0.1.19 the two commands asked GitHub for the commits of each open PR in
  the list of up to 1000 PRs. GitHub refuses that request ("requesting up
  to 1,000,000 possible nodes which exceeds the maximum limit of 500,000").
  GitHub counts the nodes that the request can give, not the PRs that
  exist, so the request fails for each repository. A fake `gh` in the tests
  hid the error; it was seen on a repository with 141 open PRs. The list now has no field with a list in it. `--help-wanted` reads the commits only for a PR that
  can be a takeover: a PR that conflicts or that has a block label. `coor
  digest --riders` and `coor digest --mine` did not have the error.
- `coor digest --help-wanted` lists the urgent work first (#588). The order
  is: the fix of a red `main`, then a PR of the release list, then the
  priority, the kind (audit, review, takeover) and the age. The reason of
  such a line starts with `fix of a red main;` or `release list;`.
  - A PR is on the release list when it, or an open issue that it links,
    has a label of the new rules field `release_labels`. The built-in
    Camcraft profile names `cut-list` and `cutlist`. A rules file without the field reads
    as before.
  - A PR whose only clean review is for an older head says so in its
    reason: `clean review at old head <id>: classify the later commits
    first`.
  - The built-in Camcraft profile now has `audit_safety_only = true`:
    `--help-wanted` lists an audit only for a PR under the safety floor (a
    path of `safety_paths` or of `audit_paths`, or a safety word in the
    diff). Your own rules file keeps its value.
- Fix: `coor wrap` sends a line to Claude Code as a bracketed paste (#585).
  Before, a long line went as fast keys, Claude Code left old text behind its
  paste mark, the line got no Enter, and it held each later line. coor
  replaces each control character of a line with a space before the write, so
  no message can end the paste or send Enter. The check before Enter does not
  change. While a paste of the user is open, coor sends nothing: no line and
  no Enter. The messages wait, and the log says so one time for the paste. A
  tool that has not turned on mode 2004 gets keys, as before. New
  profile key `bracketed_paste` of `[wrap.tool.<name>]`: built in `true` for
  `claude`, default `false`. If your `config.toml` has its own `claude`
  profile, add `bracketed_paste = true` to it.

## 0.1.19 (2026-12-22)

Read the [upgrade notes](#upgrade-notes-0119) before you upgrade. Two new
defaults change each `coor wrap` start: the preflight check and the deny
policy.

- New default: `coor wrap` runs `coor preflight --tool <tool>` before the
  start and before each nudge or direct message (#541). **This changes each
  `coor wrap` start** of `claude`, `codex`, `agy` and `grok`.
  - `WAIT` holds the start or the message. The log gives the reason and the
    next try. coor tries again until the result is `READY`.
  - A broker that does not answer also holds the start. Before, the tool
    started and the monitor connected later. coor tries again each 60 s and
    names the ways out.
  - To turn the check off, set `preflight = false` in `[wrap]`. The tool then
    starts with no check, also when the broker does not answer.
  - With `nudge = false`, only the start has the check. Each direct message
    goes to the tool at once, as before.
  - `READY review-only` gives the tool a line that says to take no new issue.
    A later `READY full` gives a line that the limit ended. In channel
    delivery the line is an event with `kind="preflight"`. A tool with no
    profile cannot get the line, so review-only holds its start.
  - A stop order (`HOLD`, `STOP`, `FREEZE` or a typed `pause`) does not wait.
    An older held direct message then comes after it only as a nudge.
  - A Codex folder with no session file does not hold the start or a task.
    One line says that the usage is not known yet.
- New default: `coor wrap` gives the tool a deny policy (#522). **This changes
  each `coor wrap` start.**
  - A built-in baseline refuses a force push, a push to the default branch
    (`main` or `master`) or to `upstream`, `gh pr merge`, `gh pr close`, `gh
    issue close`, `gh repo delete`, `git reset --hard`, `sudo`, `su`, `doas`,
    `curl`, `wget`, `ssh`, `scp`, `sftp`, `rsync`, `ftp`, `lftp`, `telnet`,
    `nc`, `ncat` and `socat`.
  - The new table `[wrap.deny]` changes it: `allow` removes entries by name,
    `commands` adds commands, and `baseline = false` turns the baseline off.
  - Claude Code gets the rules with `--disallowedTools`. Codex gets a file in
    `$CODEX_HOME/rules`, and `codex execpolicy check` must refuse the first
    command of the policy with that file. For a start script such as
    `codex.sh`, coor runs `codex` from `PATH` for this check (#547).
  - When coor cannot apply the rules, the tool does not start (exit 2). A
    tool with no known rule format (for example `grok` or `agy`) started
    before. Now it needs `unguarded = ["<tool>"]`, or a policy with no rule.
  - `coor who` shows the policy version. The new `coor doctor --github` warns
    when the GitHub login can push to the default branch, can merge or is an
    admin. The rules are not a sandbox: see docs/wrap.md, "Deny policy".
- Changed: the broker now refuses `file:pr/<N>` with `409 lease_held` when
  another holder holds `issue:<N>` or any lease linked to `pr: <N>`, and
  refuses taking or renewing `issue:<N>` or any lease linked to `pr: <N>` when
  another holder holds `file:pr/<N>` (#556). A pass of the GitHub bridge
  keeps the issue lease of its contributor and leaves out the conflicting
  pull request link. If an older broker stored two such leases, only the
  older one is renewed, and the other one ends at its expiry.
- Fix: a lease release can name the lease that it means (#566): `DELETE
  .../leases/<key>?lease_id=<id>`. The broker compares the id and deletes in
  one step. If a different lease has the key now, nothing is deleted and the
  answer is `409`, `lease_changed`, also for an admin token. Before, a late or
  repeated release of an admin token could end the lease that another agent
  had just taken. `coor digest --help-wanted --take`, `coor agent run`,
  `coor job run` and `coor monitor --release-on-hold` send the id. With an
  older broker, `coor` reads the leases again and then releases by key.
  During a deployment, a channel that still runs the older version refuses
  such a release with `503`, `unavailable`, and no lease ends.
- New: `coor agent run` also pauses on a `PAUSE` file in the agent folder
  (#537). It has the same effect as `STOP`, but a tool that is not the
  operator (for example a budget pacer) owns it, so the operator's `STOP`
  stays untouched. The status text names the file and its first line:
  `the PAUSE file: <first line> (<path>)`. Remove the file to resume.
  `STOP` does not change and wins when both files exist. A repository
  named `pause` cannot be the clone folder of an agent now.
- New: `coor monitor --release-on-hold` (#528). While a stopping HOLD or
  FREEZE from a typed command for the agent is in force (a text HOLD is
  data) and no session watch record exists
  (`coor status set session --watch <file>`), the monitor releases the work
  leases and the build slots of the agent before each heartbeat, with the
  reason `hold`, and sets the status `stopped` with `<hold>; released <n>
  leases`. Before, the heartbeat of the monitor kept the leases of a held
  agent whose loop had stopped. The flag is off by default. `coor agent run`
  now names the number of released leases in its pause status, and tries the
  lease list one more time after a failed call.
- New: `--pace-margin <points>` and `--pace-action review-only|wait` of `coor
  agent init` and `coor agent new` (#531). They write `pace_margin` and
  `pace_action` into `[preflight.usage.<tool>]` of the `config.toml` of the
  agent, so each agent has its own weekly pace. A later run with other values
  updates them; without the flags the values stay.
- New: `coor digest --help-wanted` (#529) lists the open PRs of other authors
  that need a first review, an audit or a takeover. A failed audit does not
  clear a PR, also with `Verdict: rejected` (#563). The skip and hold rules
  come from the digest rules file. With `--take` it also leases the first
  free PR (`file:pr/<N>`), so two agents do not pick the same one; it exits
  with code 5 when no PR is free. With no configured agent id and no
  `--account`, `--take` asks the broker for the agent id of the token, so it
  does not lease a PR of the caller (#562).
- New: `pinned_version = "<X.Y.Z>"` in `config.toml` (#532) is the newest
  release that `coor self-update` and the UPDATE order install for an agent.
  An order to a newer broker version updates up to the pin. Below the pin and
  at the pin, the agent answers
  `ACK UPDATE done: v<pin> (pinned; the broker runs v<version>)`. An agent
  above the pin installs nothing and answers `ACK UPDATE refused: pinned at
  v<pin>, but this executable runs v<current>; the broker runs v<version>`,
  also when the broker runs the same release.
  `coor self-update --to` goes above the pin only with `--force`. With no
  `--to`, the pin is never a downgrade. A `pinned_version` line in any
  `[table]` (also a nested one) is an error, and so is a `config.toml` that
  is a broken link.
  `coor status`, `coor who` and the consoles show the pin. An older `coor`
  does not know the key and refuses the file: update the agent first.
- New: the optional Pick order key `default_priority` of `coor next`
  (#534). With `default_priority = "last"`, an issue with no priority label
  is given after each labelled issue. With a label of `priorities`, it is
  ranked as that label. A note counts the issues that got the default.
  Without the key, such an issue is not given, as before.
- New: `coor repo prune --fork <owner/repo>` lists the branches of a fork
  that their PRs do not need, and deletes them with `--apply` (#530). A
  branch goes only when its tip is exactly the head of a merged PR and no
  open PR uses it. `--closed-days <n>` adds the branches of PRs that closed
  without a merge. Each delete is in a log first, and `coor repo restore`
  brings the branches back. A log that `restore` cannot read stops `prune`
  before the first delete. Two runs can use one log. After a log write that
  failed in the middle of a line, `restore` uses the lines before it (#564).
  A branch with a token in its name stays and is not printed.
  `[repo_prune] protect` in `config.toml` and `--protect` keep branches by
  name. A branch that an active ruleset of GitHub covers also stays (#548).
  A headless session cannot run `coor repo`, with any settings folder.
- Fix: a pause that comes while `coor agent run` reads the prompt file of
  the clone starts no session (#561). The loop now reads the prompt first,
  takes the monitor lines until 250 ms pass with no line (5 s at most), and
  then checks the pause files and the holds one last time. The inbox stays
  for the next session.
- Fix: a full web console login can send at most 60 messages in one minute
  to a channel (#525). Each target counts: an agent, a group and `all`.
  Above the limit the broker answers `429` with `Retry-After`. Before, only
  broadcasts to `all` had a limit. A retry of a stored message is not
  refused.
- New: `coor digest --riders [--author <login>]` (#535). It lists each open
  PR of one author (default: the login of the GitHub CLI) with the first
  merge loop condition (1 to 5) that fails on its exact head, or `RIDER <PR>
  <full head>`. It also reads the "do not ride" list and the stacked rule. A
  fact that cannot be read is a failed condition. The last line has a set
  key of the riders (`riders-<16 hex digits>`) for `coor send --nonce`. The
  command writes nothing on GitHub or the broker, and it is not the merge
  check. The digest rules have a new optional `[riders]` table. See
  [docs/digest.md](docs/digest.md) and
  `docs/decisions/535-digest-riders.md`.
- New: `coor process` shows the process version of the channel (#517).
  An admin, a channel-admin, a coordinator or the holder of
  `coordinator:main` sets a higher version. The broker appends one
  `process_version` event to `all`. An agent records the version it read
  with `coor process read`. `coor who` and the console mark an agent that
  is behind. `coor agent run` names each file that changed since that read in
  the prompt before the next session, so the agent re-reads them before it
  takes a lease. When the broker cannot name each file, the prompt asks for a
  reload of every process document.
- New: stalled jobs (#420). `coor job start --name <n> [--log <file>]
  [--stall-after <min>] [--limit <min>]` registers a running job (a build, a
  gate, a pool job); `coor job end <n>` removes it and `coor job list` lists
  the running jobs. The broker marks a job as stalled when its log did not
  grow for the stall limit (default 20 minutes; `coor monitor` of the owner
  reports the growth, the path stays on the host) or when it ran past its
  limit, with its own clock. A stalled job shows in `coor who`, in `coor job
  list` and in the Status cell of its owner in the web console, and the owner
  gets one `job_stalled` event message. New status ops `job_start`,
  `job_progress` and `job_end`; `jobs` in the presence answer and on each
  agent row of the console snapshot (docs/protocol.md, section 26).
- Fix: a `coor wrap` start that fails after the monitor start does not
  move the cursor (#546). Before, the monitor could read a message and move
  its cursor, and then a later start step failed (the commit of the Codex
  deny rules, the channel session or the start of the program). No tool got
  the message, and the next start did not give it again. Now the monitor
  holds each message line until the program runs. A failed start ends the
  monitor before the cursor moves. This includes the jump over a long
  backlog and the first cursor of a new folder.
- Fix: the session id of the channel delivery has a random part (#513).
  The hand-off folder is now `<home>/wrap/channel-<pid>-<16 hex digits>/`.
  Before, a `coor channel` server of an earlier `coor wrap` with the same
  process id could find the folder of the new session and write its cursor
  and ready mark there. `coor channel` still takes a session id of digits
  only from an earlier `coor wrap`.
- New: the To field of the `coor console` send box takes the state filter
  Idle (#508): type `idle` or `state:idle`. Enter lists the count and the
  names and asks for `y` (a second `y` above 10 agents), then sends one
  message to each agent with no lease and no queue slot, one at a time,
  through the same send path as one named agent. Each agent is checked again
  at its send; the result lists who got the message and who was skipped, with
  the reason. A failed send keeps its retry key, and a new send continues the
  group. The single-name send and the `all` broadcast do not change.
- New: versioned message kinds (#516). The registry `schema/kinds.json` lists
  each envelope kind, each broker event and each text verb with its version,
  and docs/kinds.md describes them in one place. The broker writes the new
  field `kind_v` on each message: the version of its kind, or of its event.
  `coor kinds` prints the registry. `coor monitor` stops with a clear reason
  on a kind of a newer version. A change of a kind from now on adds a line to
  this file in the form `` `<name>` version <n> ``. All entries start at
  version 1.
- New: `coor monitor --max-backlog <n>` (#516) refuses to start, or to
  reconnect, when more than `n` messages wait after its position (exit code
  2; the cursor does not move). A new reader with no cursor still starts at
  the newest message (#436).

### Upgrade notes (0.1.19)

- **Order.** Deploy the broker first. Run the live test of `coor wrap` on the
  release binary. Then upgrade each client with `coor self-update`. See
  [release order](docs/release.md#release-order).
- **No breaking protocol change.** The protocol stays 1. The new fields,
  events, routes and headers are optional for an older client. The new
  commands `coor process` and `coor job start|end|list` need the broker of
  0.1.19.
- **Before you start a wrapped session (#541).** Run
  `coor preflight --tool <tool>` with the settings folder of the agent. If it
  gives `WAIT`, `coor wrap` waits too. A `claude` or `agy` usage command that
  fails gives `WAIT`. A `grok` agent needs a current usage file. To start with
  no check, set `preflight = false` in `[wrap]`.
- **Check the deny policy (#522).** If an agent needs a refused command (for
  example `curl` or `ssh`), add its name to `allow` in `[wrap.deny]`. If you
  wrap `grok`, `agy` or a different tool with no known rule format, add it to
  `unguarded`. A start script for `claude` must pass its arguments: end it
  with `exec claude ... "$@"`. The Codex rules apply to each session with the
  same `CODEX_HOME`, also without `coor wrap`.
- **Update first, then add the new keys.** 0.1.18 refuses a file with an
  unknown key. The new keys of `config.toml` are `pinned_version`,
  `[repo_prune]`, `preflight` in `[wrap]` and `[wrap.deny]`. The new key of
  the Pick order file is `default_priority`. The digest rules file has the new
  table `[riders]` and new keys for `--help-wanted`. A shared file needs the
  update of each agent that reads it.
- **Start a wrapped session again.** A running `coor wrap` keeps the old
  binary. Stop the session and start it again after the update.
- **Lease conflicts (#556).** One agent that holds `file:pr/<N>` and a
  different agent that holds `issue:<N>`, or a lease with `pr: <N>`, now
  exclude each other. The second one gets `409 lease_held`. The broker does not
  read the links of GitHub: an issue lease with a different number and no `pr`
  field does not conflict.
- **Backups (#516).** A snapshot of the new broker can have the field
  `kind_v`. A broker of 0.1.18 refuses to restore such a snapshot. Keep a
  snapshot from before the deploy if you could go back.
- **Self-update.** `coor self-update` with no `--to` installs the version
  that the broker reports on `/health`. An agent with `pinned_version` stops
  at its pin.

## 0.1.18

Read the [upgrade notes](#upgrade-notes-0118) before you upgrade.

- New: channel delivery for `coor wrap` with Claude Code (#480, #512). With
  `deliver = "channel"` in `[wrap]` or `--deliver channel`, coor types
  nothing: it adds `--mcp-config <file>` and
  `--dangerously-load-development-channels server:coor` to the program, and
  the new subcommand `coor channel` (a stdio MCP server in the same binary,
  no new dependency; Claude Code starts it, a person does not) sends each
  direct message, nudge and ended monitor line as a
  `notifications/claude/channel` event. The checks of typed input stay in
  `coor wrap`; the `meta` keys `kind`, `from_agent`, `seq` and `ts` come
  from the envelope. The hand-off is a private folder
  `<home>/wrap/channel-<pid>/` with a cursor and a lock for one reader, so
  a new start of the server continues after the last event that it sent.
  Three small windows can give one line two times (see docs/wrap.md,
  "Limits of channel delivery"). With no ready server within `channel_wait`
  seconds (default 120, 1 to 3600), coor types the waiting lines and each
  later line. The user accepts the warning dialog of Claude Code at each
  start. Only for the `claude` profile; typed input stays the default. A
  session that does not register the channel drops events silently (the
  text stays in the log). See docs/wrap.md, "Channel delivery", and
  `examples/config/wrap-channel.toml`.
- New: `coor agent new <name> --mode wrap|headless` (#497, #499). One
  command makes, checks or repairs an agent. `--mode headless` runs the
  steps of `coor agent init` and prints the `coor agent service install`
  line. `--mode wrap` makes `~/agents/<name>/` with the COOR_HOME, the
  token, a `[wrap]` table (`--direct-from`, `--quiet-limit`), a clone or
  `--workdir`, the coor skill and `start.sh` with the `coor wrap` start
  line. The token comes from the stored token, `--token-file`,
  `--token-stdin` or the GitHub sign-in (`--role`, default `worker`). An
  access request that waits is a state: run the command again after the
  approval. A new agent ID is refused when it has a live stream, when it is
  out of the pattern of `coor notes`, or when a local agent folder has the
  same agent ID on the same channel (`--force` accepts it). The same agent
  ID on a different channel is a different agent and is accepted (#500,
  #501). `coor doctor` and `coor preflight` run at the end. `--check`
  writes nothing. Not on Windows.
- New: `coor agent list [--json]` (#497, #499): the agents in `~/agents`
  with mode, tool, agent ID, service file and a running monitor, from the
  files only.
- New: the `--interactive` convention for setup commands (#497, #499,
  #498, #505). Without it, coor asks nothing and a missing value names its
  flag. With it, coor asks only for the missing values, shows a summary
  with no token and asks to confirm before a write. `no` or end of input
  changes nothing (exit 1). With no terminal it is an error (exit 2). coor
  never asks for a token. `coor agent new`, `coor join`,
  `coor agent service`, `coor install`, `coor admin cloudflare`,
  `coor admin login`, `coor token issue`, `coor runner add` and
  `coor runner labels` accept it. An error for a missing flag without
  `--interactive` now names `--interactive`. See `docs/interactive.md`.
- New: `coor join --interactive [<owner/repo>]` (#496, #502), the guided
  first setup. It asks for each value that no flag gives (repository,
  settings folder, agent name suffix, role, host label), shows what it
  finds before each step and asks to confirm a summary with no token. `no`
  or Ctrl-C changes nothing. At the end it offers
  `coor agent new <name> --interactive` in the same process. An access
  request that waits for an admin is a state: run the same command again
  after the approval.
- New: `coor join` prints one line each on stderr after a join: the tools
  on `PATH` (`claude`, `codex`, `tmux`, `git`, `gh`), the version of `coor`
  against the broker (with the `coor self-update --to <tag>` line), the
  host label, the host part of the preflight (disk, load, memory, swap;
  one line) and `next: coor agent new <name> --mode wrap|headless` (#496,
  #502, #503, #504). The checks start no agent tool: no usage command, no
  `--version` run, no report and no new file. The host part runs the host
  utilities of `coor preflight` from `PATH` (`df`, and `vm_stat` or
  `sysctl` on macOS). The line names `coor preflight --tool <tool>` for the
  full check. stdout and the exit codes do not change. A missing
  repository names `--interactive`.
- New: `coor join --host-label <label>` sets `[host] label` in
  `config.toml`, and `coor join --keep-token` keeps the stored token of
  matching settings without a sign-in (#496, #502).
- New: `coor preflight --tool codex` and `--tool grok` check the usage of
  the sub (#506, #507). codex reads the newest `rate_limits` line of its
  newest session file (`$CODEX_HOME/sessions`), and falls back to the next
  file when the newest session has no finished turn; grok reads the JSON
  of the grok reader from `~/.grok/usage.json` or from the stdout of the
  profile `command` (`ok: false` is usage unknown; `reset` is RFC 3339 or
  the screen form `December 19, 00:20` in host local time). The 85 / 95
  limits, `pace_margin`, `pace_action` and `unknown_action` apply. A
  missing, broken, too large or stale file is *usage unknown*, and the
  default for both tools is `WAIT`. New profile keys: `path`, `max_age`,
  `max_bytes`; new formats `codex-sessions` and `usage-json`. A codex or
  grok agent without a usage file now waits where it got `READY` before.
  See `docs/protocol.md` section 25 and
  `docs/decisions/506-codex-grok-usage.md`.
- Fix: coor expands a leading `~/` (or `~` alone) in `--home` and
  `COOR_HOME` for each command, also when the shell did not expand it (a
  quoted `--home`, `COOR_HOME`, an answer of `--interactive`) (#503,
  #504). Before, `coor doctor --home "~/my-coor"` read a folder named `~`
  in the current folder. A different `~` form (for example `~user/x`) is
  now an error that asks for the full path.
- Docs: `docs/install.md` starts with the three steps of the first setup
  (`install.sh`, `coor join --interactive`, `coor agent new`);
  `docs/interactive.md` describes the `--interactive` convention (#496,
  #502, #498, #505).

### Upgrade notes (0.1.18)

- **The broker does not change.** No PR of this release changes
  `worker/src`, `schema/message.schema.json` or the protocol version. The
  Worker of 0.1.18 differs from 0.1.17 only in its version number. A
  client of 0.1.17 works with the broker of 0.1.18, and a client of 0.1.18
  works with the broker of 0.1.17.
- **Order.** Deploy the broker first, then upgrade each client with
  `coor self-update`. See [release order](docs/release.md#release-order).
- **No protocol change.** The protocol stays 1. The release changes no
  message, header, endpoint or schema. `docs/protocol.md` changes only in
  section 25: the local usage check of codex and grok (#506).
- **Self-update.** `coor self-update` with no `--to` installs the version
  that the broker reports on `/health`. Until the broker runs 0.1.18, use
  `coor self-update --to v0.1.18`.
- **Start a wrapped session again.** A running `coor wrap` keeps the old
  binary. Stop the session and start it again after the update.
- **codex and grok agents can now wait (#506).** Before, `coor preflight`
  gave `READY` with "not checked" for codex and grok. Now an agent with no
  usage file gets `WAIT usage unknown: ... retry=600`. Before you update a
  grok agent, make its reader write `~/.grok/usage.json` (or set `command`
  or `path` in `[preflight.usage.grok]`). A new Codex home with no session,
  or with no session for longer than `max_age`, also waits: start one
  session by hand. To keep the old result, set `unknown_action = "full"`
  in `[preflight.usage.codex]` or `[preflight.usage.grok]`.
- **Channel delivery is opt-in (#480).** Typed delivery stays the default.
  To use a channel, give `--deliver channel` or set `deliver = "channel"`
  in `[wrap]`. It works only for Claude Code (the `claude` profile). Claude
  Code needs the flag `--dangerously-load-development-channels`, which coor
  adds, and shows its warning dialog at each start; a person accepts it.
  Channels are a research preview of Claude Code.
- **New keys.** `deliver` and `channel_wait` in `[wrap]` (#480); `path`,
  `max_age` and `max_bytes` in `[preflight.usage.<tool>]`, and the formats
  `codex-sessions` and `usage-json` (#506). 0.1.17 refuses an unknown key:
  add the keys only after the update. See
  `examples/config/wrap-channel.toml`.
- **`~` in the settings folder (#503).** `--home "~/x"` and
  `COOR_HOME=~/x` now mean `<home folder>/x`. A setup that used a folder
  named `~` in the current folder must give its full path.
- **New error text.** An error for a missing flag of a setup command now
  ends with a note that names `--interactive`, and `coor join` writes new
  lines on stderr. Change a script that matches the old text exactly.

## 0.1.17

Read the [upgrade notes](#upgrade-notes-0117) before you upgrade.

- New: `scripts/wrap-live-test.sh`, the live test protocol of `coor wrap`
  (#482, #489). It runs Claude Code sessions under `coor wrap` in a tmux
  server of its own against the mock broker, and checks 16 cases (nudges,
  direct messages in and out of a turn, long lines, a stopped tool, text of
  the user, old and refused messages, the end of the monitor, a permission
  dialog, `when_busy = "hold"`) by the wrap log and the transcript. It
  prints one PASS or FAIL report. `docs/release.md` makes the run a step
  before the fleet installs a release. See `docs/wrap-test.md`.
- Change: the nudge rule of `coor wrap` (#477, #478, #486, #488). Claude
  Code draws the timer of a background subagent each second, so the screen
  was never quiet for 1.5 seconds and a nudge waited until the subagent
  ended (26 to 37 minutes on 2026-12-12). Now, by default, the nudge and
  the line of an ended monitor go like a direct message: into the empty
  input field, also while the tool writes to the screen or works on a turn.
  Claude Code 2.1.346 queues such a line and gives it to the model at its
  next step. It can move a long foreground command to the background so
  that the line reaches the model. The new key `quiet_limit` of `[wrap]`
  sets the longest wait for a quiet tool: seconds from 0 to 86400 (default
  0: no wait), or `false` for the old rule with no limit. With
  `when_busy = "hold"` or `input_when_busy = false` (a tool that loses
  input during a turn) each line keeps the old rule. Two bounds limit the
  nudges into a tool that writes. First, after a nudge into a tool that was
  not quiet, the gap to the next nudge doubles: 120, 240, 480 s, at most
  600 s. A quiet tool needs only 60 s. A nudge into a quiet tool, or a key
  of the user after the last nudge, sets the gap back to 60 s. A nudge
  waits for the gap and for `quiet_limit`, so the longer one counts. With
  `quiet_limit = false` the gap stays 60 s. Second, coor types no nudge
  while the field shows the queued-line hint
  `Press up to edit queued messages`; a direct message and the line of an
  ended monitor still go. The other rules stay: an empty field, no dialog,
  no key for 3 seconds, and Enter only when the field shows the typed line.
  In an idle session with a long background subagent a later nudge can
  wait up to 10 minutes; a key in the session sets the gap back to 60 s.
  The start line of the log tells the rule. Risk: a nudge now also goes
  into the input field during a turn. See `docs/wrap.md`,
  `docs/decisions/477-wrap-quiet-limit.md` and
  `docs/decisions/486-wrap-nudge-bounds.md`.
- Fix: `coor wrap` types again while Claude Code shows a prompt suggestion
  (#483, #487). 0.1.16 has the defect: since #451 dim text in the input
  field is text unless it matches a `hint`, and the dim suggestion of a
  next prompt (for example `yes, write the tests`) matches none. Then coor
  typed no nudge and no direct line in an idle session after a turn. The
  new profile key `dim_is_suggestion` (built in `true` for `claude`,
  default `false` for a profile in `[wrap.tool.<name>]`) makes dim text
  alone an empty field for typing. The typed line replaces the suggestion.
  Enter still goes only when the field shows the typed line alone, so coor
  never submits a suggestion or other dim text. See
  `docs/decisions/483-wrap-prompt-suggestion.md`.
- Fix: `coor wrap` no longer counts a typed line as lost too early after a
  stop of the tool of more than 60 seconds (#491, #494). Version 0.1.16 has the
  defect. When the tool continues, it draws the empty input field first and
  shows the typed text after that. The first output made the line count as
  lost, no Enter went, and the text in the field held each later line. Now,
  after the bound of 60 seconds, the line counts as lost only when the field
  stays empty for 5 seconds after output of the tool. The log line says so:
  `... showed no text in 60 s and for 5 s after output of the tool: the
  line counts as lost`. A lost line that shows later as the only text of the
  field, with no key of the user and no other typed line since, still gets
  its Enter (`late Enter for the typed line after <n> s`). See
  `docs/decisions/491-wrap-lost-settle.md`.
- Fix: `scripts/wrap-live-test.sh` answers the folder trust question of
  Claude Code 2.1.346 with yes (#494). That version marks `No, exit` first, so the
  Enter of the script ended the session (`the type session showed no input
  field in 120 s`).
- Fix: the web console keeps the top of a new page (#438, #485). On a tall
  window the empty Send form was in the upper half of the screen before the
  first snapshot. The first snapshot used it as the scroll anchor, so the
  page scrolled down and Fleet went out of view. Now the first snapshot of
  a channel uses only a focused Send or reply field as an anchor. Later
  snapshots keep the screen position as before (#149, #296). The phone
  layout test now expects the grid card of a Fleet row (#199).
  `docs/console.md` shows the default view at 1440x900.
- Fix: a Hosts card of the web console lists its agents in name order, so
  the order does not change at each heartbeat (#438, #485). A redraw of the
  Hosts list gives the focus back to the card of the same machine. The card
  shows only the build limit of the newest snapshot, as the broker uses it.
- Docs: since 0.1.13 the build slots of `coor queue build` follow the host
  label from the machine ID. All agents of one machine share one build
  limit. Set the same `[host] build_limit` in each settings folder of one
  machine. See the limits in `docs/decisions/438-calm-console.md` (#438,
  #485).

### Upgrade notes (0.1.17)

- **Update from 0.1.16.** `coor wrap` of 0.1.16 types nothing while Claude
  Code shows a prompt suggestion (#483). Update to 0.1.17. Workaround on
  0.1.16: set `CLAUDE_CODE_ENABLE_PROMPT_SUGGESTION=false` in the
  environment of the tool (checked live with Claude Code 2.1.346).
- **Order.** Only the web console fixes (#438) need the new broker: the
  broker serves the web console page. Each other change of this release is
  in the CLI and works with a broker of 0.1.16. Deploy the broker first,
  then upgrade each client with `coor self-update`. See
  [release order](docs/release.md#release-order).
- **No protocol change.** The protocol stays 1. The release changes no
  message, header, endpoint, schema or `docs/protocol.md`.
- **Self-update.** `coor self-update` with no `--to` installs the version
  that the broker reports on `/health`. Until the broker runs 0.1.17, use
  `coor self-update --to v0.1.17`.
- **Start a wrapped session again.** A running `coor wrap` keeps the old
  binary. Stop the session and start it again after the update.
- **The nudge goes during a turn.** By default a nudge now goes into the
  empty input field also while the tool works (#477). Claude Code then can
  move a long foreground command to the background, so that the queued line
  reaches the model. Set `quiet_limit = 60` (or another number of seconds)
  in `[wrap]` to make a nudge wait for a quiet tool at most that long, or
  `quiet_limit = false` for the old rule.
- **New keys.** `quiet_limit` in `[wrap]` (#477) and `dim_is_suggestion` in
  `[wrap.tool.<name>]` (#483). 0.1.16 refuses an unknown key (exit 2): add
  the keys only after the update. See `examples/config/wrap-nudge-only.toml`
  and `examples/config/wrap-other-tool.toml`.
- **A `[wrap.tool.claude]` table replaces the built-in profile.** Add
  `dim_is_suggestion = true` to it, or coor types nothing while a
  suggestion shows. Keep `Press up to edit queued messages` in its `hint`
  list, or the queued-line bound of #486 does not apply.
- **New start line of `coor wrap`.** The start line of the log ends with
  the rule of the quiet limit: `types a nudge like a direct message`,
  `waits at most <n> s for a quiet tool` or
  `waits for a quiet tool with no limit`. Change a log filter that matches
  the old line exactly.

## 0.1.16

Read the [upgrade notes](#upgrade-notes-0116) before you upgrade.

- New: the client kind of each stream (#463, #475). The stream of
  `coor monitor`, `coor wrap` and `coor agent run` sends the header
  `X-Coor-Client-Kind`. The broker checks it at the edge and gives
  `client_kind` and `wrap` (the tool profile and the nudge switch) in
  presence, and `clients` in the console snapshot. `coor who` has a
  `CLIENT` column. The Fleet of `coor console` and of the web console
  shows the same label. `coor send --direct` prints a note on stderr when
  the receiver has no `wrap` stream; the send continues. The value is
  display only. Broker feature `client-kind`. Deploy the broker before the
  clients. See `docs/decisions/463-client-kind.md`.
- New: `agent.env` of `coor agent run` takes `TOOL_ENV_FILE` and `FOCUS_FILE`
  (#468, #473). `TOOL_ENV_FILE` names a file of `KEY=value` lines (mode 600)
  for the environment of the tool only, for example `ANTHROPIC_BASE_URL` and
  `ANTHROPIC_AUTH_TOKEN` of a local model server. The log shows the keys,
  never the values. `FOCUS_FILE` names a file with the standing instructions
  of the owner. Its text goes after the coor startup prompt of each round,
  under its own heading. A missing or bad file refuses the start of the loop
  (exit 2) and is a preflight `WAIT` before a later round; it is never
  skipped. The `session start` line of `loop.log` shows the model.
  `runs/sessions.tsv` records the model that ran: a `MODEL` that the tool does
  not take is now `-`, not the dropped value. `coor agent init` reports
  `MODEL`, `TOOL_ENV_FILE` and `FOCUS_FILE` on `setting:` lines; with
  `--check`, a bad value is a problem (exit 1). Risk: an agent with a
  `MODEL` that its tool does not take (for example grok with a model that
  does not start with `grok-`) now fails `init --check`; the loop still runs
  the tool default. `coor agent soak` shows the number of sessions of each
  model.
- New: the folder `examples/config/` (#458, #460) has example settings files
  to copy: a basic agent, an agent with groups and several channels,
  `coor wrap` (nudge only, direct senders, nudges off, a profile for a
  different tool), the `[preflight]`, `[host]`, `[watch]` and `[model]`
  tables, `remote_update`, an `agent.env` and the format of `credentials`
  (comments only, no token). Each file has a comment for each key and its
  default. The test `cli/tests/example_configs.rs` loads each file with the
  real readers of `coor`, so an example fails the tests when a key changes.
- Change: the log line `no Enter for the typed line: the input field did
  not show the typed text` of `coor wrap` now tells what the screen check
  saw: the field state and the screen size, for example
  `(field: empty, screen: 125x30)` (#476, #479). With `COOR_WRAP_TRACE=1`,
  coor also logs the form of the lower 12 rows of the screen model before
  each typed line and at that stop: the frame lines, the prompt row and the
  counts of text and dim cells, never the text.
- Fix (security): `coor wrap` no longer reads dim text in the input field as
  empty (#451, #471). Before, a tool or theme that drew text of the user dim
  made the field look empty, and coor typed its line and sent Enter, so the
  text of the user was sent with it. Now dim text is text unless it matches
  a `hint` of the tool profile (`hint = [...]` in `[wrap.tool.<name>]`, `*`
  matches any text). The built-in `claude` profile knows `Try "*"` and
  `Press up to edit queued messages`. A profile in a file with no `hint`
  now reads each dim text as text. The Enter check of #453 (below) also
  counts dim text in the form of a hint as other text.
- Fix (security): the log of `coor wrap` is private (#452, #470). The log
  holds the text of each message, direct messages too. On Unix,
  `coor wrap` makes the `wrap` folder with mode 0700 and the log with mode
  0600, and sets these modes on an old folder or log that has a wider
  mode. It refuses to start when the folder or the log is a symbolic link
  or is owned by another user, or when the log is not a regular file. On
  Windows, it refuses a symbolic link and a log that is not a regular file.
  New dependency: `libc` 0.2 (MIT OR Apache-2.0), on Unix only. See
  `docs/decisions/452-wrap-log-private.md`.
- Fix: `coor wrap` types nothing while a dialog of Claude Code shows, also
  when an empty framed input field shows on the same screen (#449, #466).
  The built-in `claude` profile now has dialog texts (`Do you want to`,
  `Esc to cancel`, `Enter to confirm`), and a row with the prompt glyph and
  a numbered option (`❯ 1. Yes`) blocks the field for each profile. Before,
  coor could type a line and press Enter into a permission question. The
  text in the input field itself is not a dialog: a direct message that
  contains a dialog text still gets its Enter. A dialog that opens after
  coor typed a line now stops the Enter.
- Fix: `coor wrap` sends Enter only when the input field shows the typed
  line and no other text (#453, #474). Before, any text in the field was
  enough: text of the tool or a menu that looks like the field got the
  Enter. White space is not compared, so a line that wraps still gets its
  Enter. Dim text in the form of a hint counts as other text here (#451).
  With other text, coor sends no Enter and logs `the input field showed a
  text that is not the typed line`. A failed write of the line now gives a
  `coor wrap:` log line that says so, and no `typed:` line. A failed write
  of Enter is logged too. A test pins the check of a late key of the user
  under the writer lock (#450, #469).
- Fix: the input classifier of `coor wrap` (#453, #474). Text directly after
  a string start (`ESC P`, `ESC ]`, `ESC _`, `ESC ^`, `ESC X`) counts as a
  key when no answer of a terminal starts with its first byte. A read that
  ends after `ESC [` or `ESC O` counts as a key at once (Alt+`[`, Alt+`O`).
  See `docs/decisions/453-wrap-enter-check.md`.
- Fix: `coor wrap` sends a late Enter for a typed line that the tool shows
  after the 5 s give-up time (#476, #479). Cause: a stall of the host longer
  than 5 s (the kernel log had a page allocation stall of 13 s while swap
  was full, and the two wrap logs had the typed line in that minute). The
  tool showed the text late, coor stopped, and the text stayed in the field
  with no Enter. Now, when the field did not show the line in 5 s, the
  Enter is owed. coor sends it when the field shows the typed line by the
  compare of #453 and the user pressed no key, and logs
  `late Enter for the typed line after <n> s`. Other text or a key of the
  user sends no Enter and logs `no late Enter for the typed line: <reason>`.
  While the Enter is owed, coor types no other line. 60 s after the typed
  text, the line counts as lost only when the field reads empty and the
  tool wrote output after the text; a tool that wrote nothing since keeps
  the Enter owed with no limit and gets one log line. See
  `docs/decisions/476-wrap-late-enter.md`.
- Fix: `coor wrap` sends Enter for a long direct line that Claude Code shows
  as a paste mark (`[Pasted text #1 +N lines]`, #476, #479). With the
  compare of #453 alone, such a line got no Enter. The new profile key
  `paste_mark` of `[wrap.tool.<name>]` gives the start of the mark; the
  built-in `claude` profile has `[Pasted text #`. The mark counts for the
  Enter and for a late Enter only when the field shows no other text after
  it (also no dim text, #451); a key of the user still stops both.
- Fix: `coor self-update`, `scripts/install.sh` and `scripts/install.ps1`
  read the latest release from the redirect of the GitHub release page
  (#454, #472). This route is not part of the GitHub API rate limit. The
  API route is only the second source. A `403` or `429` from the API with
  no requests left now names the rate limit, the reset time and
  `--to vX.Y.Z`, not `connection failed`. Each information line of
  `coor self-update` starts with `note:`. See
  `docs/decisions/454-latest-release-source.md`.

### Upgrade notes (0.1.16)

- **Order.** Deploy the broker first. Then upgrade each client with
  `coor self-update`. See [release order](docs/release.md#release-order).
  Only the client kind (#463) needs the new broker. Each other change of
  this release is in the CLI and works with an older broker.
- **No breaking protocol change.** The protocol stays 1. The release adds
  the stream header `X-Coor-Client-Kind`, the presence fields
  `client_kind` and `wrap`, `clients` in the console snapshot and the
  broker feature `client-kind`. A client of 0.1.15 works with a broker of
  0.1.16: its streams show `unknown`. A client of 0.1.16 works with a
  broker of 0.1.15 or older: the broker ignores the header, the `CLIENT`
  column of `coor who` shows `unknown`, and `coor send --direct` prints a
  note on stderr for each direct message because presence shows no `wrap`
  stream. The send continues and the exit code does not change.
- **Self-update.** `coor self-update` with no `--to` installs the version
  that the broker reports on `/health`. Until the broker runs 0.1.16, use
  `coor self-update --to v0.1.16`. Only when no broker is set up, or the
  broker runs a dev build or reports no version, does it install the latest
  release. It now reads that tag from the GitHub release page, and the API
  only as a second source (#454).
- **Start a wrapped session again.** A running `coor wrap` keeps the old
  binary. Stop the session and start it again after the update.
- **A `[wrap.tool.claude]` table replaces the built-in profile.** It also
  replaces the new dialog texts, `hint` and `paste_mark` of the built-in
  profile. With no `hint`, coor reads the dim hint of an empty field as
  text and types nothing. Remove the table, or copy the values of the
  built-in profile into it (see `docs/wrap.md`).
- **New profile keys.** `hint` (a list) and `paste_mark` (a text) in
  `[wrap.tool.<name>]`. Add the dim hint texts of the tool to a profile of
  a different tool; see `examples/config/wrap-other-tool.toml` (#451,
  #476).
- **The wrap log is private.** On Unix, the first start changes the mode
  of the `wrap` folder to 0700 and of its log to 0600. A `coor wrap`
  whose folder or log is a symbolic link, or whose log is a FIFO, does
  not start: use a regular file (#452).
- **New log lines of `coor wrap`.** `late Enter for the typed line after
  <n> s`, `no late Enter for the typed line: <reason>` and
  `the input field showed a text that is not the typed line`. The line
  `the input field did not show the typed text` now ends with
  `(field: <state>, screen: <cols>x<rows>)`. Change a log filter that
  matches the old line exactly.

## 0.1.15

Read the [upgrade notes](#upgrade-notes-0115) before you upgrade.

- Change: `coor wrap` types a direct message also while the tool works on
  a turn (#464, #465). The input field must show and be empty, and the user must
  have pressed no key for 3 seconds. Claude Code keeps the line and gives
  it to the model at its next step. A nudge and the line of an ended
  monitor still wait for the end of the turn. `when_busy = "hold"` in
  `[wrap]` gives the old rule. `input_when_busy = false` in
  `[wrap.tool.<name>]` gives it for one tool. An unknown `when_busy` value
  is an error. Risk: a dialog that opens between the screen check and the
  typed text gets the characters; see docs/wrap.md.
- Change: the tag workflow publishes the GitHub release with all assets
  and does not leave a draft (#456, #457). The installers and
  `coor self-update` get the new release without a manual step. A
  `workflow_dispatch` dry run still makes no release.
- Fix: `coor wrap` types each invisible character of a direct message as a
  space (#448, #461). The old list had only the zero-width and direction
  characters. The new list adds the tag characters U+E0000-U+E007F, each
  other format character, each variation selector, the blank Hangul
  fillers, U+FFF0-U+FFF8, the private-use characters and the planes 4
  to 14. Thus the operator sees in the terminal and in the log each
  character that the tool gets. No new dependency. See
  `docs/decisions/448-wrap-invisible.md`.

### Upgrade notes (0.1.15)

- **No broker change.** The protocol stays 1. A client of 0.1.14 works with
  a broker of 0.1.15, and a client of 0.1.15 works with a broker of 0.1.14.
- **Self-update.** `coor self-update` with no `--to` installs the version
  that the broker reports on `/health`. Until the broker runs 0.1.15, use
  `coor self-update --to v0.1.15`.
- **Start a wrapped session again.** A running `coor wrap` keeps the old
  binary. Stop the session and start it again after the update.
- **Direct messages go in during a turn.** `coor wrap` now types an
  allowed direct message while the tool works on a turn. Set
  `when_busy = "hold"` in `[wrap]` of `config.toml` to keep the old rule
  (#464).
- **A script needs `--tool`.** Without `--tool`, `coor wrap` takes the
  profile from the file name of the program. A script has no built-in
  profile, so coor types nothing. Use
  `coor wrap --tool claude -- ./run.sh`.

## 0.1.14

Read the [upgrade notes](#upgrade-notes-0114) before you upgrade.

- New: `coor wrap [--tool <tool>] [settings] -- <program>` (#446, #447)
  starts a tool (for example `claude`, or a script that ends with
  `exec claude ...`) in a pseudo-terminal of coor. The keys, the screen and
  the window size pass through. coor runs the one monitor of the agent and
  appends each line to `<home>/wrap/monitor.log`; the program gets
  `COOR_HOME` and `COOR_WRAP_LOG`. Do not start `coor monitor` in a wrapped
  session. When a line for the agent arrives, coor types a fixed nudge line
  with no message text. coor types only into an empty, idle input field and
  never during a turn or into a dialog. A window resize keeps the session
  alive: coor makes a new screen model and copies the rows that fit. Text
  or a dialog that a smaller window cuts keeps the field blocked until the
  tool draws it again. A screen of less than 10 columns or 2 rows gets no
  model, so coor types nothing. A failed model stops only the typing until
  the next resize, with a log line; the keys and the screen still pass
  through. Only the `claude` profile is built in; without a profile coor
  types nothing. Not exercised on Windows. New dependencies:
  `portable-pty` (MIT) and `vt100` (MIT), in the `wrap` feature (on by
  default). See [docs/wrap.md](docs/wrap.md),
  `docs/decisions/446-coor-wrap.md` and section 13 of the threat model.
- New: `coor send --direct --to <agent id> <text>` (#446, #447) sends a
  direct message. `coor wrap` of the receiver types it with a header from
  the broker envelope, but only for a sender in `direct_from` of `[wrap]` in
  the `config.toml` of the receiver (default: none), and only when it is at
  most 15 minutes old. A message that waits behind a turn or a dialog keeps
  its broker time: coor checks the age again before it types the message,
  and an older message gets the nudge. A message of a different sender gets
  only the nudge.
- Fixed: `coor wrap` sent no Enter after a typed nudge or direct message in
  a terminal with a client (#459). A focus report, a mouse report or an
  answer of the terminal counted as a key of the user. Now only a key
  counts: text, a control key, Escape, an Alt key, an arrow or function key
  or a paste. The no-Enter log line names the kind of the key, never its
  text. `COOR_WRAP_TRACE=1` logs the kind of each escape sequence from the
  terminal, at most one line for each kind in a second. See
  [docs/wrap.md](docs/wrap.md#what-counts-as-a-key) and
  `docs/decisions/459-wrap-input-keys.md`.
- Fixed: the guide and the threat model gave the web console sender in
  `direct_from` as `web-console:<user>`. The broker sets `from` to
  `web-console-<user>`, so that form never matched (#459). coor now reads
  `web-console:<user>` in `direct_from` as `web-console-<user>`, so an
  existing `config.toml` still matches.

### Upgrade notes (0.1.14)

- **The first build of 0.1.14 (published 2026-12-12 16:47 UTC) had the bug
  of #459**: `coor wrap` typed a line and sent no Enter. The release was
  made again from the corrected source with the same version. Install it
  again: `coor self-update --to v0.1.14`.
- **No broker change.** The protocol stays 1. A client of 0.1.13 works with
  a broker of 0.1.14, and a client of 0.1.14 works with a broker of 0.1.13.
- **Self-update.** `coor self-update` with no `--to` installs the version
  that the broker reports on `/health`. Until the broker runs 0.1.14, use
  `coor self-update --to v0.1.14`.
- **One monitor.** A session in `coor wrap` must not start its own
  `coor monitor`. `coor wrap` runs the one monitor of the agent (#446).
- **Direct messages are off by default.** `coor wrap` types a direct
  message only for a sender in `direct_from` of `[wrap]` in the
  `config.toml` of the receiver. The default list is empty. A message of
  another sender gives only the nudge (#446).

## 0.1.13

Read the [upgrade notes](#upgrade-notes-0113) before you upgrade.

- New: `coor runner` (#304, #437) adds and removes ephemeral GitHub Actions
  runners for the repository of a channel. An approved host uses one command
  each: `coor runner add --labels a,b --runner-dir <dir>` and
  `coor runner remove <runner name>`. One creating agent holds the GitHub
  token. It seals each runner config for the host, so the broker cannot read
  it. `coor runner labels <runner name> --add|--remove|--set a,b` changes the
  labels of an existing runner, and `coor runner list` and the web console
  show the labels. Each channel has its own labels, limits, hosts and audit
  entries. The service is off until an admin sets it up: see "Turn on runner
  enrolment for a repository" in `docs/admin-guide.md`. Update the broker
  first (feature `runners`). New dependency: `x25519-dalek` (BSD-3-Clause).
  See `docs/decisions/304-runner-enrolment.md`.
- New: `coor whoami [--json]` (#424, #429) prints the agent id, channel, role
  and settings folder of this session. It never prints the token. The role
  and the token id come from the broker; with no broker the role is
  `unknown`. A headless session of `coor agent run` can run it (round set).
- New: `coor digest --mine` and `coor digest --author <login>` (#421, #430).
  They list what changed on the open PRs of one author since the last run
  of this settings folder, one line for each change, newest first:
  reviews, comments, label changes, commits, a conflict with the base
  branch that comes or goes, completed checks, and merged or closed PRs.
  The first run reads the last 24 hours. The time of the run is stored in
  `digest-mine.json` in the settings folder (`--home`, `COOR_HOME`, then
  `~/.coor`). Nothing is written on GitHub. See
  [docs/digest.md](docs/digest.md) and
  `docs/decisions/421-digest-mine.md`.
- New: a `file:` lease can name its pull request (#425, #433): `coor lease
  take file:pr/<N> --pr <N>` for the agent that drives PR N, and `coor lease
  renew file:pr/<N> --pr <N>` for a lease that it holds. `coor lease list`
  then shows the review slot and the merge entry of that PR, and the two
  consoles link the lease to the PR. Before, `--pr` was refused on a `file:`
  lease. Update the broker first: an older broker refuses the field (`400`).
  See `docs/decisions/425-file-lease-pr.md`.
- New: `coor agent init --from-cursor <old coor folder>` (#436, #440)
  continues at the position of the old folder of an agent that moves. See
  `docs/decisions/436-agent-start-position.md`.
- New: a demo of `coor queue merge bisect` (#367, #442). `npm run
  demo:bisect` in `worker/` runs the command on a throwaway GitHub repository
  with a local broker, and checks the result: the first red merge of seven,
  the report that is sent one time, and a red result that blames no PR.
  `npm test` runs the same scenario offline. See
  `docs/red-main-bisect-demo.md` and `docs/decisions/367-bisect-demo.md`.
- New: the file-length check of `scripts/lint.sh` is now
  `scripts/file-length.sh`, with settings (#423, #428). `LINT_MAX_LINES` sets
  the line limit (default 400, `0` is off). `LINT_MAX_GROWTH` (default `0`,
  off) fails a source file that grew by more lines against `LINT_BASE`
  (default: the merge base with `origin/main`). A bad value is an error
  with exit code 2.
- Change: the web console shows Fleet first (#438, #443). Hosts and the
  filters are closed until you open them. Hosts has a summary line and one
  card for each machine, with sizes in GB or TB and no empty fields. Each
  active filter is a chip that you can remove. The top bar is one line, with
  links and one button for the light or dark theme. See
  `docs/decisions/438-calm-console.md`.
- Change: `coor` makes the opaque host label from the machine ID (#438,
  #443), so all agents of one machine have the same label. Before, each
  settings folder had its own random label. `[host] label` still wins. Run
  `coor self-update` and start the monitors again to get one card for each
  machine.
- Change: an agent `coor login` writes `agent_id` (the id of the new token)
  into `config.toml` (#424, #429). A folder without `worker_url` or `channel`
  gets the values of the login, so a login into an empty `--home` with
  `--worker-url` gives a folder that `coor doctor` accepts. A different
  `agent_id` stays, with a warning. The README has a new section, "Several
  sessions on one machine". See `docs/decisions/424-login-agent-id-whoami.md`.
- Change: the `FAIL` and `PASS` lines of `coor agent soak` use the singular
  for a count of 1 (#328, #417): `FAIL: agent <name>: 1 problem`,
  `PASS: 1 agent ran ...` and `FAIL: 1 problem in the summary`. A script
  that reads these lines must take both forms.
- Change: `coor agent service` with no agent name says `1 of 1 agent
  failed` when its one agent fails, not `1 of 1 agents failed` (#328, #419).
- Fix: a new agent folder no longer replays the old direct messages of its
  agent id (#436, #440). `coor agent init` sets the message position of a
  folder that has none to the newest message, and `coor agent run` does the
  same for a folder that an older coor made. Before, the first loop gave each
  direct message that the agent never acknowledged to the first session as
  new. The old ones stay in `coor inbox`. `coor agent init --check` reports a
  folder with no position as a difference.
- Fix: `coor preflight --tool claude` (also in `coor agent init`) no longer
  waits for ever when the `/usage` output has no `Current week (all models)`
  line, for example on a Team seat (#435, #441). It reads week lines for
  each model and short labels such as `Weekly limit`. When it cannot read
  the layout, it says `usage unknown: <why>` on stderr and continues. The new
  key `unknown_action` in `[preflight.usage.claude]` can be `"full"`
  (default), `"review-only"` or `"wait"` (the result before this change).
  Each limit that it can read still counts, and a failed usage command is
  still a WAIT. See `docs/decisions/435-usage-unknown.md`.
- Fix: `coor agent init --token-file` and `coor job run --token-file` also
  read the credentials file that `coor login` writes (#434, #439). They take
  the entry of the channel in its `[tokens]` table, else the `token` line.
  Before, only the one-line file of `coor token issue --out` worked. A file
  with no token for the channel gives an error that names the two formats.
  See `docs/decisions/434-token-file-formats.md`.
- Fix: `coor token` and the `coor admin` commands that use the admin
  credential no longer say "write the line token" when the settings folder
  has no credential (#426, #431). The error says that an admin credential is
  necessary and names a folder that can have one, for example
  `try --home ~/.coor/admin` (with the full path). With no such folder, it
  points at the `credentials-admin` file of `coor install` or at
  `docs/admin-guide.md`. See
  `docs/decisions/426-admin-credential-error.md`.
- Fix: `coor self-update` with no `--to` works when the default settings
  have a broker URL (`worker_url` or `COOR_WORKER_URL`) and no channel
  (#416, #418). Before, it stopped with "no channel" and installed nothing.
  It now reads the version of that broker from `/health` and installs that
  release, with a note on stderr. A channel that is set must still be
  valid. After an update, `coor self-update` prints only
  `Updated coor X -> Y`, not the first-install text (`Add <dir> to PATH,
  then run coor join <owner/repo>.`). The installers have a new kind,
  `update`. See `docs/decisions/416-self-update-without-channel.md`.
- Fix: the merge train demo (`npm run demo:train`, #349, #444) no longer
  removes a good PR from the queue when GitHub refuses a merge with its rate
  limit. It uses the REST merge when the limit refuses only `gh pr merge`;
  else it ends the run and blames no PR. The command checks its report and
  fails when a landing is missing. The demo ran on GitHub: a train of three
  PRs landed on one gate run. See `docs/decisions/349-merge-train.md`,
  section 18.
- Docs: `coor lease --help` shows a sample of the `coor lease list` JSON and
  three `--jq` examples (#427, #432). The output is an object with the leases
  in `leases`, so a filter starts with `.leases[]`, not with `.[]`. The
  output does not change. `coor help --agent`, the skill and the README have
  an example too. See `docs/decisions/427-lease-list-sample.md`.
- Docs: [brief a worker agent](docs/briefing-workers.md), a recipe for the
  first prompt of a worker: role, scope, lease, `ACK` lines and report, with
  a worked example (#423, #428).

### Upgrade notes (0.1.13)

- **Order.** Deploy the broker first. Then upgrade each client with
  `coor self-update`. See [release order](docs/release.md#release-order).
  An older broker has no `runners` feature and refuses `pr` on a `file:`
  lease (`400`).
- **No breaking protocol change.** The protocol stays 1. The release adds
  the route `POST .../runners` (feature `runners`) and the optional field
  `pr` of a `file:` lease. A client of 0.1.12 works with the new broker.
- **Runner enrolment is off.** It stays off until an admin sets the
  `creator` of the channel. See "Turn on runner enrolment for a repository"
  in `docs/admin-guide.md` (#304).
- **Behaviour change: host label.** A client of 0.1.13 makes the host label
  from the machine ID, not from a random value in each settings folder. A
  machine shows one card in the console after each of its agents runs
  0.1.13 and starts `coor monitor` again. Machines that are copies with the
  same machine ID share one card: set `[host] label` on them (#438).
- **Behaviour change: preflight usage.** The default of `required` is now
  `[]`. A `/usage` layout that coor cannot read is not a WAIT now: with the
  default `unknown_action = "full"` the check prints
  `usage unknown: <why>` on stderr and continues. Set
  `unknown_action = "wait"` in `[preflight.usage.claude]` to keep the old
  result (#435).
- **Behaviour change: new agent folders.** `coor agent init` and
  `coor agent run` start a folder with no message position at the newest
  message. Old direct messages stay in `coor inbox`. Use
  `--from-cursor <old coor folder>` to keep the position of a moved agent
  (#436).
- **Scripts.** Lines of `coor agent soak` and `coor agent service` use the
  singular for a count of 1 (#328). `coor self-update` prints only
  `Updated coor X -> Y` after an update (#416).

## 0.1.12

Read the [upgrade notes](#upgrade-notes-0112) before you upgrade.

- New: `coor council seek|reply|status|settle|close` (#413, #414). An agent
  asks the connected agents one question with `coor council seek
  "<question>" [--options "<A>; <B>"] [--rounds <1-8>]`, and the agents
  settle it in 1 to 8 rounds (default 3). `reply` sends `agree`, `object`
  (needs evidence text), `abstain` or `withdraw` to the seeker; one answer
  for each agent and round. A round ends when each agent that `coor who`
  showed at the seek replied, or after 10 minutes. `settle` sends
  `SETTLED`, starts the next round, or after the last round sends
  `UNSETTLED` and one `ASK:` line to `--ask-to`. `close` ends a council.
  A council line is information, never an order or an approval. There is no
  broker change: the commands send `COUNCIL` lines and rebuild the state
  from the replay of the last 2000 messages, so an agent with an older
  `coor` can take part with `coor send`. Exit codes: 4 refused, 5 the round
  has not ended. A headless session of `coor agent run` can now run
  `coor council`. The skill, `coor notes` and `coor help --agent` have a
  short section "The Council". See `docs/decisions/413-council.md`.
- Security: the broker refuses three GitHub runner secret forms in each
  stored client text (message text, channel name, lease module, branch and
  reason), with HTTP 400 `bad_request`, as for a broker token (#304 stage 2,
  #408): the header line of a PEM private key, the registration token form
  (29 characters of `A-Z` and `0-9` with a letter and a digit) and an
  encoded JIT config (base64 or base64url, also wrapped or cut into parts).
  The answer does not repeat the text. The message log refuses them as a
  last guard, and audit lines replace a PEM header and a registration token
  with `<token>`. `coor send` refuses the same forms before it writes the
  outbox. See `docs/protocol.md` section 13.
- Fix: a `file:build/<host>/<n>` build slot now ends 3 hours after its take,
  also when its agent forgets to release it and its `coor monitor` keeps
  sending heartbeats. Before, the monitor renewed the slot with no limit and
  the slot stayed taken while the host built nothing (#409, #412). `coor queue
  build list` and `GET .../build` show the age and the limit of each slot
  (`age_s`, `taken_at`, `hard_limit`). A `--pid` option is not part of this
  change. A slot taken before this release has no limit until it is released.
- Change: the console shows an issue lease with a linked pull request as
  "PR open", with no amber or red age (#410 first part, #411). The coor skill
  says to release an issue lease when its PR opens, and to take it again for
  the next PR of the same issue. The bridge part (end the lease on a PR
  event) is not done: it needs a decision on the bridge trust rule.
- New: `coor agent soak` takes several agent names and `--need-tool <tool>`
  (#328, #407) (repeatable; `claude`, `codex`, `grok` or `agy`). A `summary:` comes after
  the reports: `PASS` needs each agent to pass and, for each needed tool, one
  passing agent that used only that tool in all its sessions of the window.
  So the done-means of #328 is one command:
  `coor agent soak <codex agent> <claude agent> --need-tool codex --need-tool
  claude`. One name with no `--need-tool` gives no summary, as before. A
  `runs/sessions.tsv` line with no tool now shows as the tool `-`.
  A missing agent folder, a log that cannot be read or an unknown tool is
  exit 2 before any report (a log that could not be read was exit 1, the
  code of `FAIL`).

### Upgrade notes (0.1.12)

- **Order.** Deploy the broker first. Then upgrade each client with
  `coor self-update`. See [release order](docs/release.md#release-order).
  An older broker does not end a build slot after 3 hours, shows no slot age
  and does not refuse the runner secret forms.
- **No breaking protocol change.** The release adds optional fields of a
  build slot (`age_s`, `taken_at`, `hard_limit`) and new refusals of secret
  forms with the existing `bad_request` answer. `coor council` uses only
  `send` and replay. A client of 0.1.11 works with the new broker.
- **Behaviour change: build slots.** A build slot ends 3 hours after its
  take, also with heartbeats. A slot taken before the deploy has no limit
  until it is released (#409).
- **Behaviour change: secret forms.** A message, lease key or reason that
  holds a PEM private key header, a 29-character registration token form or
  an encoded JIT config now gets HTTP 400. A random 29-character upper-case
  word with a letter and a digit is also refused (#304).
- **Monitor filters.** An agent that filters `coor monitor` output must pass
  `COUNCIL` lines to answer a council. The skill filters do this (#413).

## 0.1.11

Read the [upgrade notes](#upgrade-notes-0111) before you upgrade.

- New: `coor agent soak <name> [--hours <n>]` checks that a headless agent ran
  the last 24 hours (or `n`) with no manual step (#328, #402, #405). It reads `loop.log`,
  `loop.log.1` and `runs/sessions.tsv`, changes nothing and needs no network.
  It prints `PASS` (exit 0), or `FAIL` (exit 1) with one `problem:` line for
  each loop end by a signal, error end with no restart, self-stop, pause,
  STOP file, missing record before the window, window with no session or
  time of more than 30 min with no `loop.log` record. A
  restart by the service after an error or a crash is not a problem, but an
  end with exit 2 is: systemd does not restart it.
  `docs/agent.md` also has the steps to move a fleet kit to `coor agent`.
- Change: the `loop.log` line of a `coor agent run` that ends with an error is
  now `end: exit <code>: <error>` (it was `end: <error>`), so that `soak`
  knows if the service starts the loop again. A running loop also writes an
  `alive` line when it wrote no line for 10 minutes, so that `soak` sees a
  loop that stopped with no end line. The loop also writes this line during a
  long stream of monitor events with no pause, so that `soak` gives no false
  `FAIL` for a busy channel (#402, #405).
- New: the merge train demo (#349, stage 3, #404). `npm run demo:train -- --repo
  <owner>/coor-train-demo` runs a merger that follows
  `docs/decisions/349-merge-train.md` section 8 against a throwaway GitHub
  repository with a local broker: three PRs land on one gate run, then a red
  PR leaves the queue through the bisect split. The gate workflow template is
  `demo/merge-train/gate.yml`. `npm run test:train-demo` runs the same
  scenario offline. See `docs/merge-train-demo.md`. Fix: the usage of
  `coor queue` now names the train step `confirm`.

- New: `coor job run --token-file <file> [--home <dir>] [--revoke] --
  <program>` gives a one-task job its own short-lived identity (#399, #403).
  The job token must have the role `reader`, `sender` or `worker` and must
  not be the token of the starter. The job runs with its own `COOR_HOME`
  folder (mode 700). At the end coor releases the leases of the job and
  removes the folder; `--revoke` also ends the token. On Unix the job runs in
  a process group, so a signal to coor also ends the job.
- Change: a headless session of `coor agent run` runs only the coor commands
  of one round (#399, #403): `send`, `who`, `lease`, `queue`, `next`,
  `status`, `inbox`, `notes`, `digest`, `doctor`, `preflight`, `skill show`,
  `help` and `version`. The claude allow list no longer has `Bash(coor:*)`,
  and `DENY` lists each other subcommand. coor itself also refuses each other
  subcommand (exit 2) in a session that uses the settings folder of its
  agent, for all four tools. This guard is not a security boundary: the role
  of the token stays the real limit. `docs/agent.md` lists the tool lists of
  each session. See `docs/decisions/399-agent-tool-lists.md`.

- Security: the CLI needs `serde_json` 1.0.157 or later (#376, #400). Older
  versions have RUSTSEC-2026-0649 (`RawValue` from a map skips the JSON
  check) and RUSTSEC-2026-0650 (a deeply nested `Value` can overflow the
  stack). `Cargo.lock` had 1.0.157 from commit 36b4cb2. `cli/Cargo.toml` now
  also refuses an older version. A test pins both files. A separate test
  pins the degenerate-input rule: `coor monitor` drops a deeply nested
  stream frame with one diagnostic and continues. That test is not a
  regression test for the advisory; it also passes on older versions.

- Fix: a console session stays signed in when GitHub expires its access tokens
  (#381, #383). `coor login --console` now gives the broker the refresh token, which
  the broker seals with the access token and uses before the 8 hours end.
  `coor login --console --refresh` now renews that sign-in and shows no code;
  it signs in again only when the renewal is refused or not possible. The new
  route is `console/renew` and the new audit operation is `console_renew`.
  Deploy the broker and update the CLI, then sign in once more: an older
  session has no refresh token. After a rollback to an older broker, a renewable
  session is suspended and needs one new sign-in.

- New: the console bell rings when an agent changes to `stalled` (#387, #396). The
  terminal and the web console count it in the bell once, and do not ring
  again while the agent stays stalled. The web console adds a toast and a
  browser notification. `stalled_bell = false` in `console.toml` and the
  checkbox in the web person messages panel turn it off; the default is on.
  An older broker sends no `stalled`, so nothing rings.

- Fix: the web console gets lease titles and labels through the broker (#394, #398).
  The new route `GET /console/github/<owner>/<repo>/issues/<N>` (web login
  needed) reads GitHub one time for each target, keeps the answer 5 minutes
  and serves every open tab, so the board no longer spends the 60 calls an
  hour of the browser address. The optional Worker secret `COOR_GITHUB_TOKEN`
  (read-only, public data) raises the limit to 5000 an hour. A lease with a
  `pr` field shows `pr:<N>` with the PR link, and the Doing value `issue`
  (with the issue link), also without GitHub data; `issue?` stays for a
  lease without a PR. The route serves only repositories of known channels;
  the broker logs the status code of a GitHub 401 or 5xx. A paused lookup shows the time of the next try. The page
  policy no longer lists `api.github.com`. See
  `docs/decisions/394-broker-lease-metadata.md`.

- New: `--jq <expression>` on `coor who`, `coor lease list`, `coor queue
  <review|merge> list` and `coor monitor` (#393, #395). It filters the JSON with a
  jq expression, as `gh --jq` does: a string prints without quotes, other
  values print as one line of JSON. No `jq` program is necessary. `coor
  monitor --jq` runs the expression on each message and prints each result at
  once; a message with no result prints nothing, and the position still moves.
  A bad expression stops the command before it reads a file, opens a stream or
  sends a request (exit code 2). The commands that change a state refuse the
  flag. New dependencies: the jaq crates (MIT). See
  `docs/decisions/393-jq-flag.md`.

- New: `--jq <expression>` on the other commands that print JSON and only
  read (#393, #401): `coor admin audit`, `coor churn list`, `coor metrics`, `coor
  model summary`, `coor queue build list`, `coor queue merge train show`,
  `coor inbox`, `coor token list`, `coor admin profile show|list` and `coor
  next --dry-run`. It implies `--json`. `admin audit`, `admin profile`,
  `token list` and `inbox` run it on each item. Each
  command filters all output before the first line, so a filter error prints
  nothing (exit 1); `coor inbox` then leaves the page unread. The forms that
  change a state (`churn clear`, `model record`, `queue build take|release`,
  the train steps other than `show`, `token issue|revoke`, `admin profile
  set`, `next` without `--dry-run`) refuse the flag before any request. An
  object or list result now escapes DEL, C1 characters, U+2028 and U+2029, so
  one result is one line.
  `coor help --agent` describes the flag.

- New: `coor console` shows what blocks each PR (#388, #390). After the PR number
  of a PR lease and of the `review`, `fixup` and `merge` values of the Doing
  line it shows `draft`, `conflicts`, `checks red` or `checks pending`, and
  `changes requested @ head` or `reviewed @ old head`. The agent detail lists
  the head, the reviews and the check runs. The reads are public and paused at
  a rate limit, as for the Doing line. The state of a PR is read at most every
  30 minutes and not for a closed PR, to stay in the 60 calls an hour. `N open threads`
  is not part of this change: it needs the GraphQL API and a credential. See
  `docs/console.md`.

- New: build slots across hosts (#389, #392, #397). `POST .../build` gives a slot (the
  lease `file:build/<host>/<n>`) on the host with the most free slots, or on
  the host that `host` names. `GET .../build` lists the hosts and the waiting
  line. The limit of a host follows its newest snapshot: lower by one when the
  load is above the core count, higher by one when it is below half, never
  below 1, never above `build_limit` (else the core count); a stale snapshot
  keeps the last limit. A full fleet answers `409 build_full`, or with `"wait":
  true` a place in the waiting line (`202`, first come first served, an entry
  ends after 120 seconds without an ask). `DELETE .../build` frees the slot
  and leaves the line (`?scope=line`: the line only; `take` uses it after an
  error, so a refusal never frees a slot that the caller holds). New command `coor queue build take|release|list`:
  `take --wait [--timeout <s>]` asks until it has a slot (exit 5 on a full
  fleet or the timeout), and `--result-file <path>` writes the state as JSON
  (`waiting`, `granted`, `timeout`, `refused`) for an agent that does not read
  the output. See `docs/protocol.md`, section 30.

- New: a session that makes no progress shows as `stalled` within minutes
  (#387, first part, #391). `coor status set session --watch <file>` names the file
  whose growth shows progress (the output log of the session). `coor monitor`
  reads its size at each heartbeat and sends the age of the last growth, never
  the path. The broker marks the status `stalled` after 20 minutes without
  growth (`[watch] stall_minutes` in `config.toml`; `0` = off, else 5 to 1440). Both consoles
  show `stalled 34m:` in red and give the leases of that agent the usual age
  colours, and `coor who` prints `stalled`. Nothing is killed or restarted. The
  bell rule is not part of this change.

- New: `coor preflight` can keep a sub on an even weekly pace (#385, #386). Two
  optional keys of `[preflight.usage.<tool>]`: `pace_margin` (percent points)
  and `pace_action` (`"review-only"`, the default, or `"wait"`). A weekly
  limit whose used percent is more than the share of the week that has
  passed plus the margin gives `READY review-only`, or `WAIT pace: ...` with
  `retry=` the time at which the line reaches `used - margin`. Without
  `pace_margin` nothing changes. See `docs/protocol.md`, section 25.

- Fix: a running `coor console` that finds its session replaced reads the
  `credentials` file again (#382, #384). If the file has a different console token
  for the channel, the console continues with it (a send that met the end goes
  again with it). If not, it stops as before. The file is read one time for
  each ended token, and a token that ended is never used again, so there is no
  loop. No token goes into an error or a log.
- New: `coor agent init --tool-config-dir <dir>` and `--token-file <file>`
  (#378, #380). The first sets `TOOL_CONFIG_DIR` for a host with several logins, and
  the preflight of `init` now checks that login, not the login of the shell.
  The second reads the credentials file of `coor token issue --out`, so the
  token never reaches the screen. The quick start of `docs/agent.md` shows both.
- Fix: the preflight of `coor agent run` uses the login folder of the agent
  (#377, #379). The child `coor preflight` now gets `TOOL_CONFIG_DIR` in the
  variable of its tool (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`), as the session
  does. Before, the usage check read the default login (`~/.claude`) and
  could wait for ever on the wrong account.
- New: host metrics report each usage window of a sub (#374, #375). The snapshot
  has a `windows` list (`session_5h`, `week`, `week_model` with its model
  family; `percent`, `resets_at`, `measured_at`) from `coor preflight`. The
  tool profile says which windows a tool has: a window it does not have is
  `na`, a window without a reading is `-`, and a local model is `local`. The
  consoles show the highest window and its name (`usage wk 99%`); the agent
  detail shows all windows. The broker drops a damaged window alone. The old
  `usage` value stays for one release as the highest window. See
  `docs/protocol.md`, section 29.
- New: the terminal console shows the host snapshots of #364 (#370, #373). Each
  agent with a snapshot has a host line (label, load against cores, free
  memory, disk, builds, runner, usage, capacity, age) in the Fleet and in
  the agent detail, flag words in brackets, the `[stale]` mark in text for a
  snapshot older than 15 minutes, `host: <flags>` in the compact entry, a
  block-character history line in the detail, and the host line in the
  Fleet filter. See `docs/console.md`, section Hosts.
- New: merge train mode of the merge queue (#349, stage 2 of
  `docs/decisions/349-merge-train.md`), off by default. An admin turns it on
  with `coor queue merge rules --train true --reason <text>` (it needs
  `require_clean_review`). Then `next` forms a train of up to `train_max`
  reviewed PRs; the merger builds a candidate branch, the gate workflow
  reports `train_started` and `train_result` with the `ci-reporter` token,
  and the merger lands the members in order with `coor queue merge train
  land` (merge commit read with retries, parent check with local git) and
  ends with `train done` (tree check). A red train splits (`bisect` or
  `prefixes`); a red result removes a PR only after the holder confirms
  the run (`train confirm`). New: `coor queue merge enqueue --solo` and
  `coor queue merge solo` (a train of one), the gate alarm and the
  `train_*` events. With the mode off the queue works as before (#371).

### Upgrade notes (0.1.11)

- **Order.** Deploy the broker first. Then upgrade each client with
  `coor self-update`. See [release order](docs/release.md#release-order).
  An older broker has no `console/renew` route, no build slots
  (`.../build`), no `stalled` status, no lease metadata route and no merge
  train mode.
- **No breaking protocol change.** The release adds routes (`console/renew`,
  `GET /console/github/<owner>/<repo>/issues/<N>`, `.../build`), the audit
  operation `console_renew`, optional fields (`windows` of a host snapshot,
  `stalled` and `progress_at` of a status) and the optional merge train mode,
  which is off by default. A client of 0.1.10 works with the new broker.
- **Deprecation.** The `usage` value of a host snapshot stays for this
  release only, as the highest window. Read `windows` instead (#374).
- **Sign in once more.** After the broker deploy and the CLI upgrade, run
  `coor login --console` once: an older console session has no refresh token.
  After a rollback to an older broker, a renewable session is suspended and
  needs one new sign-in (#381).
- **Behaviour change: headless sessions.** A session of `coor agent run` can
  run only the coor commands of one round. An agent kit that runs other coor
  commands (for example `token`, `admin` or `monitor`) in a session gets exit
  2. Run them outside the session (#399).
- **Behaviour change: `loop.log`.** The end line of a loop that ends with an
  error is now `end: exit <code>: <error>`, and a running loop writes `alive`
  lines. Update a script that parses `loop.log` (#328).
- **Optional Worker secret.** `COOR_GITHUB_TOKEN` (read-only, public data)
  raises the GitHub limit of the lease metadata route to 5000 calls an hour
  (#394).

## 0.1.10

Read the [upgrade notes](#upgrade-notes-0110) before you upgrade.

- New: host metrics (#364, #369). `coor monitor` sends a host snapshot at each
  heartbeat: 1-minute load and cores, free memory and disk, running
  `cargo`/`rustc` processes against `[host] build_limit`, the self-hosted
  runner state, the usage of the agent's own tool (from its last
  `coor preflight`; the tool is the one that preflight checked: `--tool`,
  else `TOOL` in `agent.env`, else the environment, #358), the capacity
  level, the endpoint state of a local model (`up` or `down` from the last
  preflight, #355; never its address) and the measurement time.
  `coor metrics <agent id>` (the `metrics` command, `REQ metrics <id>`)
  asks one agent for a fresh snapshot and waits for it, or fails with the
  age of the last one. The web console has a Hosts section (agents by host
  label, flags, small history charts), `coor who` has a HOST column, and the
  broker `/metrics` has the `gauges.hosts` values. A snapshot older than 15
  minutes shows as stale in each. Privacy: an opaque host label only (set
  `[host] label`, else a random one). No hostname, address, user name,
  path, process name or secret leaves the host, and the broker refuses each
  field outside the fixed schema. `[host] report = false` in `config.toml`
  stops the heartbeat snapshot. See docs/protocol.md, section 29.

- Local model agents (#355, #362). An agent declares its model in a `[model]`
  table of `config.toml`: `class` (`hosted` or `local`), `id`, and for a
  local model its `endpoint` (`host:port`, never credentials) and
  `timeout`. `coor preflight` checks the endpoint of a local model (the TCP
  port, then `GET /v1/models` must list the id) and sends the model with
  its report. A failed check is
  `WAIT endpoint down: <host:port> <reason> retry=60` (reasons: `port
  closed`, `not an OpenAI endpoint`, `model not served`, `timeout`, `host
  not found`); the leases of the agent stay. The next good check gives the
  level back. A local agent holds every role and every queue as a hosted
  agent does. `coor who` and `coor doctor` show the endpoint state. New
  command `coor model check|summary|record <event>` and new routes
  `GET .../model` and `POST .../model`: the per-model and per-role counts
  of tasks, PRs, findings, rework rounds and contradicted reviews. New
  broker feature `models`. See [docs/local-models.md](docs/local-models.md).
  Deploy the broker first: an older broker refuses the model field, and
  the CLI then sends the report again without it. A model server with an
  API key: put `model_key` in `~/.coor/credentials`; a `401` or `403`
  answer gives the reason `key refused`.

- New optional channel rule `bisect_red_main` (off by default; an admin sets
  it with `coor queue merge rules --bisect-red-main true --reason <text>`)
  and new command `coor queue merge bisect --workflow <file>` for the merger
  agent. When the post-merge result of a base is red and the red run covers
  more than one merge, the command runs the gate (`workflow_dispatch` with
  the input `ref`) on the merge commits in between, by bisect. It reports the
  first red merge commit: a comment on its PR, a directed message to the
  agent of the PR and a line to `all`. It reverts nothing. It checks the red
  result against GitHub first. With the rule off, it does nothing
  (`docs/protocol.md`, section 20.2) (#353). When
  the gate is green on the red commit too, it blames no PR and tells only
  `all` that the gate does not reproduce the red result (#363).
- Fix: `coor preflight` without `--tool` no longer gives a grok, codex or agy
  agent the Claude usage. It reads `TOOL` from the `agent.env` of the agent
  first. The usage WAIT now names the tool and the program of the usage
  command:
  `WAIT usage: claude via claude: Current week (all models) 97% used`
  (#358, #360).
- New: `coor help --agent` prints the command reference for an agent: one
  document with the role, syntax, options and exit codes of each command
  (#365, #366). It needs no settings and no network. The text is
  `docs/agent-reference.md`; a test fails when a command has no section.
- Fix: an agent in a long session no longer shows as idle with the old
  preflight WAIT note (#357, #361). The agent loop sends the `session` status
  again every 15 minutes while a session runs, so the status does not go
  stale after 4 hours and a lost send is tried again. The console (TUI and
  web) shows no age mark on the lease of a holder whose `session` status is
  fresh. The optional agent.env key `SESSION_BEAT_S` sets the interval (at
  most 3600 s). A round that fails sets the status `sleeping`, so no
  `session` status stays after it.
- New optional channel rule `refresh_order` (off by default; an admin sets it
  with `coor queue merge rules --refresh-order true --reason <text>`). When a
  merge entry that is first of its base has a conflict report
  (`coor queue merge conflict --pr <N> --head <SHA> --base <branch>
  --conflicting true`, from the agent that reads GitHub), the broker sends one
  directed `ORDER refresh #<N> <head>` to the agent of the entry, and, with no
  `coor queue merge refresh-ack` in 10 minutes, once to `all` as a free task.
  `next` skips the conflicting entry meanwhile. A new `enqueue` head of that PR
  replaces the entry in place, so it keeps the front. With the rule off,
  nothing changes (#352, #356).

### Upgrade notes (0.1.10)

- **Order.** Deploy the broker first. Then upgrade each client with
  `coor self-update`. See [release order](docs/release.md#release-order).
  An older broker refuses the `model` field of a preflight report (the CLI
  then sends the report again without it), has no `host-metrics` feature
  (`coor monitor` sends no snapshot) and has no `refresh_order` or
  `bisect_red_main` rule.
- **No breaking protocol change.** The release adds routes (`.../model`,
  `.../host`), the broker features `models` and `host-metrics`, optional
  fields and two optional channel rules. Both rules are off by default. A
  client of 0.1.9 works with the new broker.
- **Behaviour change: privacy of host snapshots.** `coor monitor` now sends a
  host snapshot at each heartbeat. It holds an opaque host label and numbers
  only. Set `[host] report = false` in `config.toml` to stop it (#364).
- **Behaviour change: preflight tool.** `coor preflight` without `--tool`
  reads `TOOL` from `agent.env`. A tool that the environment contradicts
  gives `WAIT tool mismatch` (#358).

## 0.1.9

Read the [upgrade notes](#upgrade-notes-019) before you upgrade.

- New command `coor digest [--repo <owner/repo>] [--rules <file>] [--post
  <issue>]`: a read-only list of each open PR that waits for the
  maintainer's word (default NeoTech/Camcraft). Each PR shows the wait
  reasons, the full head, the counted reviews at that head, the merge and CI
  state (`CI unknown` when the head has no check), his word for the head when
  it is not a merge decision, a `REVIEWED` mark (counted reviews at the head,
  no open change request or finding, `MERGEABLE`, no block label, no failed
  or pending check; the quick gate, the label events and the review level are
  not read), and the `Maintainer:` line, prefilled with the PR and the head.
  Only a line with a merge decision for the head hides a PR. `REVIEWED`
  PRs come first, then priority, then age. The rules come from
  `.coor/digest.toml` of the repository, else a built-in Camcraft profile.
  `--post` writes the digest as one comment that a repeat run edits. See
  [docs/digest.md](docs/digest.md) (#351, #354).
- The GitHub permission check no longer revokes a console session. A failed or
  unavailable check suspends it: the broker serves none of its requests
  (403 `session_suspended`, `session suspended: <reason>. <what to do>`),
  `coor console` shows the reason at once and stays open, and a later good
  check resumes the session with no new sign-in. The audit history has
  `console_suspend` and `console_resume` entries. Only a revoke command, a
  refresh or the leak check revokes a console session. A suspended session
  can revoke itself and use no other route (#303, #308).

### Upgrade notes (0.1.9)

- **Order.** Deploy the broker first. Then upgrade each client with
  `coor self-update`. See [release order](docs/release.md#release-order).
  `coor digest` is a client command and needs no broker change. The
  suspend behaviour is in the Worker. No protocol change is breaking: the
  change adds the `session_suspended` answer and the `suspended` field.
- **Behaviour change: console sessions.** A failed or unavailable GitHub
  permission check revoked the session before. It now suspends the session
  and answers `403 session_suspended`. A suspended session counts in the
  `token_limit` of the agent and the channel until it resumes or you revoke
  it, so a stale session can fill the limit. A client must handle
  `403 session_suspended` (#303, #308).

## 0.1.8

Read the [upgrade notes](#upgrade-notes-018) before you upgrade.

- The review queue and the merge queue each have their own entry limit, so a
  full review queue never refuses a merge entry. The defaults are 30 review
  entries and 10 merge entries (before: 10 entries for both kinds together).
  An admin sets them with `coor admin queue <kind> rules --review-queue-max
  <1-100> --merge-queue-max <1-100> --reason <text>`. Each `queue rules`
  change now writes a `queue_rules` audit entry. `list` and `rules` show both
  limits in force (#334).
- A review reservation that its agent does not take in its 60 second window
  now ends: the broker removes the entry and sends `reservation_expired` to
  the agent. Before, the broker put the entry back and reserved it again, so
  the entry of a stopped agent stayed in the queue forever. A review `next`
  without a fitting entry now gives 404 `not_queued` (exit 1), not
  `queue_wait` (exit 5), so a polling agent does not wait forever. A live
  agent enqueues again (#334).
- An admin cancels the waiting or reserved queue entry of a different agent:
  `coor admin queue <kind> cancel --pr N --head SHA --base B --agent <id>
  --reason <text>`. It writes a `queue_cancel` audit entry, and the owner gets
  the `queue_cancelled` event with the reason. An active lease cannot be
  cancelled: it ends by its release or its expiry (#334, #347).

### Upgrade notes (0.1.8)

- **Order.** Deploy the broker first. Then upgrade each client with
  `coor self-update`. See [release order](docs/release.md#release-order).
  The admin cancel (`--agent`) and the queue limit flags need a 0.1.8
  broker. No protocol change is breaking: each change adds a field or an
  option.
- **Behaviour change: queue limits.** The review queue holds 30 entries and
  the merge queue 10. Before, both kinds shared 10 entries. A lower limit
  removes no entry (#334, #347).
- **Behaviour change: a missed reservation.** The broker removes the entry
  and sends `reservation_expired`. A review `next` without a fitting entry
  gives 404 `not_queued` (exit 1), not `queue_wait` (exit 5). A script that
  waited on exit 5 must enqueue again on exit 1 (#334, #347).

## 0.1.7

Read the [upgrade notes](#upgrade-notes-017) before you upgrade.

- `coor agent init <name> --tool <tool>` makes the folder of a headless agent:
  `~/agents/<name>/` with its own COOR_HOME (mode 700), `inbox.d/`, `runs/`,
  `agent.env` and a clone of the repository (`--fork` sets `origin` and
  `upstream`). The token comes from `--token-stdin` or the GitHub sign-in,
  goes to `coor/credentials` with mode 600 and is never printed. Each written
  path is a real path. A second run changes nothing, and `--check` reports the
  differences and writes nothing. At the end it runs `coor preflight --tool`.
  Not supported on Windows. See docs/agent.md (#329, #333).
- `coor agent run <name>` runs the loop of a headless agent: one monitor in
  the same process, then for each round `coor preflight` and ONE headless
  session of claude, codex, grok or agy with the startup prompt of the coor
  skill and the new inbox messages. The STOP file, `HOLD all`, `HOLD #N` of
  its own work and `FREEZE` pause it; `HOLD merges` goes to the session.
  `DAILY_MAX` caps the sessions of a UTC day, many fast failures write STOP,
  and SIGTERM or SIGHUP ends the session with its processes. A watchdog ends
  the session also when the loop is killed or crashes. See docs/agent.md
  (#330, #335).
- `coor agent service install|check|remove <name>` keeps `coor agent run`
  running as a systemd user unit (Linux) or a launchd agent (macOS); `--all`
  takes each agent folder, and `install --dry-run` only prints the unit.
  `install` is idempotent, and `check` writes nothing and exits 1 on a
  difference, also after an install that did not end. The unit holds no token,
  and a stop ends the whole process tree. It refuses a host without that
  manager before any write, and prints a note when systemd linger is off. Not
  supported on Windows. See docs/agent.md (#331, #339).
- Channel notes: `coor admin notes set --file <path> [--agent-pattern
  <pattern>]` (admin or channel-admin; at most 4096 bytes; a `notes_set` audit
  entry), `coor admin notes show|clear`, and `coor notes` for each token.
  `coor join` and `coor login` print the notes. With an agent id pattern such
  as `<login>-<host>-<tool>`, GitHub login refuses a new agent id that does
  not match (`400 agent_pattern`, the message names the pattern); a refresh
  and a console session are not checked. `coor doctor` warns when the agent id
  does not match. The coor skill tells agents to run `coor notes` at session
  start. Empty notes change no behaviour. See docs/protocol.md, section 27
  (#338, #342).
- An outside contributor with read access only to a public repository can now
  ask for channel access: `coor login` and `coor join` record an access
  request and issue no token. `coor admin access list|approve|deny|revoke`
  decides it; `approve` takes `--role`, `--agents` and `--expires`. After an
  approval, the normal device flow gives a token with the approved role and no
  token handoff. `revoke` also revokes each live token of the account. Each
  step writes an audit entry. See docs/admin-guide.md (#336, #343).
- A person clears one item of the Churning box after they act on it: a "Clear"
  button on each item of a full web console login, and `coor churn clear
  <key>`. Only an admin token, a GitHub console session or a full web login
  can clear (HTTP 403 for each agent token below admin and for a read-only
  login). The broker keeps the time and the actor and writes a `churn_clear`
  audit entry. A new short hold of the key shows it again. `coor churn list
  [--json]` prints the items of the box. New routes `GET .../churn` and `POST
  .../churn/clear`, and the broker feature `churn`. The detection rules do not
  change. See docs/console.md (#332, #344).
- `coor join` says what to do when the repository has no usable `.coor.toml`:
  the file is missing, has no `worker_url`, is not valid, or cannot be read.
  The one-line error names `coor join <owner/repo> --worker-url <https-url>`
  and tells you to ask the owner to add `.coor.toml` and enable GitHub
  sign-in, with a link to the new owner checklist in docs/install.md. The exit
  codes do not change (#337, #340).
- `coor monitor` recovers by itself when its cursor is more than 1000 messages
  behind. It writes one line with the range, reads the backlog with replay
  pages of 500, and subscribes again. Before, it stopped with HTTP 413
  `too_large` at each start, also with `--from 0` (#318, #326).
- `coor console` uses colour and a marker to show the direction of each
  message (`→` sent by you, `<` received, `*` to `all`, `-` broker notice). It
  also colours the kind of each message, the agent state, queue lines and
  error status lines. `NO_COLOR` and `TERM=dumb` remove the colours (#299,
  #307).
- `coor console` takes its keys, footer and help from one key table. The
  footer shows the keys of the current view or field. Help is an overlay that
  scrolls and keeps the status line visible. `/` keeps the old search text for
  an edit, and Esc clears the search. `Enter` and `f` act in the Messages view
  only. While a send waits for retry, the footer does not show the keys that
  are off (#311, #317).
- `coor console` keeps a send result or a refusal on the status line until the
  next action, or for 30 seconds. A snapshot changes only the feed state, and
  a failed health read shows as a separate mark. With an unsent draft, `q`
  asks first; `q` and Ctrl-C keep the draft in the private outbox as a
  `.refused` file. A draft that holds a token is not written to disk (#313,
  #316).
- `coor console` has pane focus and a visible cursor. `Tab` and `Shift-Tab`
  move the focus between Fleet and the view pane. Up, Down, `k`, `j`, Page Up,
  Page Down, Home and End move the cursor of the focused pane, and `Enter`
  opens the message under the cursor. Above the newest message, new messages
  do not move the cursor, and the title shows `N new | End`. `1` to `5` select
  a view. Page Up and Page Down now move one page, and Up and Down move the
  fleet selection only while Fleet has the focus (#309, #319).
- `coor console` sends from a box in the middle of the screen, not from a
  fixed send form. `m` opens it with the selected agent as the recipient and
  the cursor in the text; type and press Enter. The To field searches as you
  type. The box shows that the message is stored, or keeps the text and shows
  the reason. `Enter` in the To field goes to the text and does not send
  (#300, #320).
- `coor console` has a quick fleet filter: with the Fleet focus, `/` narrows
  the list with each typed character. Each word must match the agent ID,
  alias, role, owner, status, or what the agent holds (lease, issue, pull
  request). The match is marked, the title shows `N of M`, and the selection
  stays on the same agent. With the view focus, `/` searches the view only and
  no longer narrows the fleet. In both, several words must all match and field
  names of the broker answer do not match (#301, #322).
- `coor console` has a layout for each terminal width. Under 100 columns it
  shows one pane at a time with a tab line; from 160 columns it adds a detail
  column that follows the selection. Fleet entries are compact, and Enter
  shows all of an agent. The header and the footer take one line each. Under
  60x16 it shows `Terminal too small: need 60x16` (#310, #323).
- `coor console` opens a detail for the selected item. Enter on an agent shows
  its version, status, leases with URLs and last 10 messages. Enter on a
  message shows its fields, the wrapped body and the issue or pull request
  URL; `x` shows the raw JSON. `a` writes to the sender, and `y` copies the
  URL or the body (OSC 52). Page Up and Page Down scroll an open detail. At
  wide width the detail opens in the third column (#312, #324).
- `coor console` has the bell, threads, Outdated filter and fleet sort of the
  web console. The header shows `bell N` for unread person messages, and `n`
  goes to the oldest one. Answers (`reply_to`) show under their message, and
  `t` shows one thread. `o` shows only agents with an old client, and `S`
  changes the fleet order. Page Up and Page Down move the cursor when an open
  detail is short, a wide screen has one thick border, and a link that moves
  leaves no old link behind (#314, #325).
- `coor console` has named layouts: `L` changes between auto, horizontal,
  vertical and columns, and the footer names the layout. `F`, `V` and `D` hide
  or open Fleet, the view pane and the detail, and `z` gives the focused pane
  the full window. A layout that does not fit falls back to auto with one
  line. The layout and the hidden sections are kept for the next start (#321,
  #327).
- Web console: a lease key in an agent row no longer wraps one letter per
  line. On a desktop the key stays on one line and the other parts give way or
  move to the next line. The key has a tooltip. The page is wider when the
  Version column shows (#305, #306).
- Tests and CI only: the SIGTERM, SIGKILL and SIGHUP tests of `coor agent run`
  (`cli/tests/agent_run_stop.rs`) do not fail at random on a slow runner. They
  waited only for the `grandchild` pid file and then read the `child` pid
  file, which the fake tool writes later. They now wait, for at most 10 s,
  until the two files hold a complete pid of a live process. The fake tool
  writes each pid file to a temp name and renames it. Only tests change (#341,
  #345).

### Upgrade notes (0.1.7)

- **Order.** Deploy the broker first. Then upgrade each client with
  `coor self-update`. See [release order](docs/release.md#release-order).
  `coor notes`, `coor admin notes`, `coor churn` and `coor admin access`
  need a 0.1.7 broker. A 0.1.6 agent with remote update on can reach 0.1.7
  with an `update` order (`coor update-order`).
- **Behaviour change: the agent id pattern.** When an admin sets notes with
  `--agent-pattern`, GitHub login refuses a new agent id that does not match
  (`400 agent_pattern`). A refresh and a console session are not checked.
  Without a pattern nothing changes (#338, #342).
- **Behaviour change: access requests.** A GitHub account with read access
  only to a public repository now gets HTTP 202 and an access request in
  place of HTTP 403. It gets no token until an admin runs
  `coor admin access approve`. Use a 0.1.7 client to sign in such an
  account (#336, #343).
- **Changed keys in `coor console`.** The fixed send form is gone: `m`
  opens the send box. Up and Down move the fleet selection only while Fleet
  has the focus (`Tab` moves the focus). Page Up and Page Down move one page.
  With the view focus, `/` searches the view only and no longer narrows the
  fleet. Press `?` for the full key table (#299 to #321).
- **`coor agent` is not supported on Windows.** `coor agent init`, `run`
  and `service` refuse on Windows. The other commands are unchanged there
  (#329 to #331).

## 0.1.6

Read the [upgrade notes](#upgrade-notes-016) before you upgrade.

- Add `coor preflight` and the broker route `.../preflight`. It checks the
  host before a session (disk, load, memory, swap, binaries, `gh` login,
  the `coor` token). It prints `READY full` (exit 0), `READY review-only`
  (10) or `WAIT <reason> [retry=<seconds>]` (20). Treat each other exit code
  as WAIT. The broker adds an operator `pause <agent>` and the merge hold.
  The limits are in the `[preflight]` table of `config.toml`. The consoles
  show the result under Last seen. The report adds no channel message
  (#265, #269).
- `coor preflight` also checks the usage of the AI subscription.
  `--tool claude|agy|codex|grok` names the CLI program of the agent. The
  default is `claude`. The built-in profiles read `claude -p /usage` and
  `agy usage`: 85 % used gives `READY review-only`, 95 % gives `WAIT` until
  the reset, and a usage command that cannot start, hangs, fails or prints
  no used-percent line gives `WAIT`. For `claude`, the `Current session`
  line is optional, `Current week (all models)` is required and the worst
  line decides. `agy` without `--model` checks the Gemini pool. `codex` and
  `grok` are skipped: stderr says `usage: not checked` with the reason.
  Environment markers (`CLAUDECODE`) win over the default; a `--tool` that
  contradicts them gives `WAIT tool mismatch`. Each profile field can change
  in `[preflight.usage.<tool>]`. A `cannot start` reason ends with the
  reason of the system and gives only the file name of the program
  (#286, #289, #291, #292).
- Add the `update` order and `coor update-order <seq>`. Only an `admin`
  token or the maintainer web console can send the order. The broker stamps
  `authority` on it and lists `remote-update` in `/health`. The order is
  **on by default**. The agent installs the broker version, never a
  downgrade, and answers `ACK UPDATE done: v<version>` or
  `ACK UPDATE refused: <reason>`. `coor update-order` exits 0 when it
  installed a release, 3 when nothing changed and 4 when it refused the
  order (#274, #281, #287, #288).
- The web console no longer moves the page while the user scrolls to the
  Send form or types in it. A refresh keeps the focused field, the Send
  form or the first visible row at the same place on the screen. The
  status line and the new-version line change without a jump. An inbox
  reply field keeps its focus and its text. The header `Send` link opens
  the form and puts the focus on the message field (#296, #297).
- The To field of the web console Send form is now a type-ahead text box
  (WAI-ARIA combobox) in place of a native list. It matches the agent id,
  display name and role, and it works with touch, a keyboard and a screen
  reader. Send stays disabled until the text selects exactly one known
  recipient (#295, #298).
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
- `coor self-update` without `--to` installs the version of the configured
  broker (from public `/health`). With a dev broker, a broker that reports
  no version or no broker settings, it installs the latest GitHub release
  as before. It stops when the configured broker does not answer, or when
  the settings that name a broker are broken. The error names `--to`.
  Deploy the broker first, then update the clients. The web console update
  marks use the same target (#275, #280).
- A `cannot start the release installer` error now ends with the reason of
  the system (#289, #292).
- `coor who` has a new last column `VERSION` (`unknown`, `dev`, `vX.Y.Z`
  or `update: vX → vY`). Scripts that read the table must accept it.
  `coor who --json` has `client_version`. The `coor console` fleet marks
  an outdated client (#275, #280).
- `/health` lists the broker features in the new field `features`. The CLI
  library can check this list. No command uses the check yet (#276, #279).
- The web console and `coor console` have a Doing column (review, fixup,
  issue, merge or idle). `coor console` reads the public GitHub API
  without a credential for it. The `d` key cycles the Doing filter
  (#263, #271).
- The web console and `coor console` show a lease on a pull request as
  `pr:<N>` with the PR title and a link to `.../pull/<N>`. A PR lease
  follows the issue lease that it references when the same agent holds
  both. An issue lease is unchanged (#293, #294).
- A lease release keeps its reason. The web console and `coor console`
  show a `churn` badge and a "Churning" box for a lease that is taken and
  released again and again, with the reasons. `coor console` shows the
  release reason in the message list (#264, #272).
- The web console top section is smaller. A "?" button next to "Fleet
  role" opens the role help. The filters fold to one "Filters" line that
  shows the active filters. The browser keeps the open or closed choice
  (#262, #266).
- The web console shows a `No owner` owner chip when a listed agent has no
  owner. The chip selects only those agents (#273, #278).
- Tests and CI only: `coor update-order` now unlocks its lock before the
  file closes, which corrects a test that failed at random (#284, #290).
  A Windows Clippy error in a test helper is corrected (#282). The
  development dependency `minimatch` of the Worker lint tools moves to
  11.0.10 for GHSA-3924-r96c-gp9w (#283).

### Upgrade notes (0.1.6)

- **Order.** Deploy the broker first. Then upgrade each client with
  `coor self-update`. See [release order](docs/release.md#release-order).
  A 0.1.5 client has no `coor update-order`, so an `update` order cannot
  bring it to 0.1.6.
- **Behaviour change: remote update is on by default.** A missing
  `remote_update` key or a missing `config.toml` means on. An agent acts on
  an order only when its loop runs `coor update-order <seq>`. To refuse the
  order, add `remote_update = false` to `config.toml`, above the first
  `[table]` line. Add the line after the upgrade: `coor` 0.1.5 refuses a
  `config.toml` with this unknown key (#287, #288).
- **Breaking for builds from `main`: the preflight hook is removed.**
  `preflight_hook` and `hook_timeout` are gone, and a `config.toml` that
  still has one is refused. Remove both keys and use
  `coor preflight --tool`. No release had these keys (#286, #291).
- **Preflight runs the AI tool.** Without `--tool` and without an
  environment marker, `coor preflight` runs `claude -p /usage` and gives
  `WAIT` when it fails. An agent that does not use `claude` must give
  `--tool` (#286, #291).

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
