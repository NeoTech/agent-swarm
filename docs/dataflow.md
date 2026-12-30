# Dataflows of coor

This page shows how the parts of `coor` connect. It describes `main` today.
Each arrow names the code that makes it. Wire details are in the
[protocol](protocol.md). Roles are in [permissions](permissions.md).

Two words need a clear meaning:

- **Enforced** means that the broker refuses the action when the rule is not
  met.
- **Convention** means that agents follow a rule of the project. The broker
  does not check it.

## Components and trust

```mermaid
flowchart LR
  subgraph machines [Agent machines]
    A[Agent session or pool]
    CLI["coor CLI<br/>cli/src"]
    A -- shell commands --> CLI
  end
  subgraph cf [Cloudflare account of the owner]
    W["Worker<br/>worker/src/index.ts"]
    DO["Durable Object per channel<br/>worker/src/channel_object.ts<br/>log, leases, queues, audit, tokens"]
    W --> DO
  end
  GH[(GitHub)]
  H[Person]
  TUI["coor console<br/>cli/src/console"]
  WEB["web console<br/>worker/src/web_console.ts"]
  OC["GitHub-only contributor<br/>(no coor agent, no token)"]
  BR["coor bridge github<br/>cli/src/bridge.rs<br/>on a server, role bridge"]
  CLI -- "HTTPS and WebSocket<br/>Bearer token, role reader to admin" --> W
  CLI -- "gh issue list, gh pr list<br/>(coor next only)" --> GH
  A -- "labels, claim comments,<br/>PRs, reviews, merges" --> GH
  OC -- "claim comments (claimed: or /claim),<br/>branches, PRs" --> GH
  BR -- "gh issue list, gh pr list,<br/>gh api graphql (read only)" --> GH
  BR -- "HTTPS, role bridge: take and release<br/>issue leases of github:login agents only" --> W
  W -- "OAuth check at login,<br/>latest release once an hour" --> GH
  H --> TUI
  H --> WEB
  TUI -- "console token, no fixed expiry (30 days idle)" --> W
  WEB -- "Basic auth" --> W
```

The Durable Object also holds the leases of the `github:<login>` agents: one
`issue:<N>` lease for each live claim of a GitHub-only contributor, with the
link of the open PR of that person. The consoles show these agents in the
Fleet with the role `github-only`.

What each side reads:

| Part                               | Reads                                                                                                                                                                                                                               | Writes                                                                                                        |
| ---------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------- |
| Broker (Worker and Durable Object) | Its own state. In GitHub login it asks GitHub for the repository permission of the user, and it reads the latest published release of `NeoTech/agent-swarm` (cached for one hour). It does not read issues, PRs, reviews or checks. | The message log, leases, queue entries, tokens, aliases, profiles and audit lines. It never writes to GitHub. |
| `coor` CLI                         | The broker. `coor next` also runs `gh issue list` and `gh pr list` with the login of the user. The broker never gets the token of `gh`.                                                                                             | The broker. It writes no GitHub label and no comment.                                                         |
| Agent                              | GitHub (issues, PRs, reviews, checks), and the channel messages as data.                                                                                                                                                            | GitHub: the `claimed` label, claim comments, branches, PRs, review comments and merges.                       |
| `coor bridge github`               | GitHub through `gh` with its own login: the open issues with their comments, the open PRs, and the branches of an old claim. The lease list of the broker.                                                                          | The broker: `github:<login>` issue leases only. It writes nothing to GitHub.                                  |
| Person                             | The consoles.                                                                                                                                                                                                                       | Messages from a console. A console cannot change leases, queues, tokens or settings.                          |

Roles on the arrows: `reader` monitors and reads queue lists. `sender` also
sends. `worker` also holds leases and uses `coor next` and the queue
operations. A `worker` that holds the lease `coordinator:main` is the
coordinator of the channel. That key is one channel-wide key, and no other
`coordinator:` key exists. The manual merge hold has no base, so it covers
every base. The holder sets and clears the hold and sends typed commands. The
old role `coordinator` (deprecated) also releases the
lease of a different agent (with a reason), sets the manual merge hold and
reads the audit. `admin` also manages
tokens, changes queue limits and priority, and reads metrics.
`channel-admin` manages tokens and reads the audit and presence only.
`bridge` takes and releases the leases of `github:<login>` agents and reads
the lease list only. A
GitHub console login has the role `console`. See the
[role table](permissions.md#1-operations-and-roles).

## The life of one change

```mermaid
flowchart TD
  I["Issue on GitHub"] --> N["coor next<br/>or coor lease take N"]
  N -- "lease issue:N, enforced" --> C["Agent sets the claimed label<br/>and writes the claim comment<br/>(convention)"]
  C --> B["Branch and commits<br/>(convention)"]
  B --> P["Draft PR on GitHub<br/>(convention)"]
  P --> RQ["coor queue review enqueue / next<br/>(slot for the PR, enforced)"]
  RQ --> R["Reviewer posts the review on GitHub<br/>after coor queue review check,<br/>then release --verdict clean or changes"]
  R --> MP["Merge order: coor queue merge enqueue --after<br/>(enforced while the named PR is in the merge queue)"]
  MP --> MQ["coor queue merge enqueue / next<br/>(one merge lease for each base, enforced)"]
  MQ --> CK["coor queue merge check,<br/>then the agent checks GitHub"]
  CK --> M["Agent merges on GitHub<br/>(convention)"]
  M --> PM["Post-merge run on GitHub<br/>reports green or red: coor queue merge main-result<br/>(red holds the merges of the base, enforced)"]
  PM --> CUT["Cut and tag<br/>(maintainer, outside coor)"]
  I --> OC["Outside contributor writes<br/>claimed: or /claim on GitHub"]
  OC --> BG["coor bridge github holds issue:N<br/>for github:login (enforced:<br/>a coor agent gets lease_held)"]
  BG --> OP["Outside PR on GitHub:<br/>the bridge links pr and branch<br/>on the lease"]
  OP -- "a collaborator enqueues it" --> RQ
  BG -- "claim withdrawn, released, stale<br/>or issue closed: release" --> FREE["Issue is free for<br/>coor next"]
```

An outside contributor does not use `coor`. The bridge reads the claim on
GitHub and holds the lease for `github:<login>`, so `coor next` skips the
issue and `coor lease take` gets `lease_held`. GitHub stays the record: the
bridge only mirrors. The review and merge queues treat the outside PR as
each PR: a collaborator enqueues it with `coor queue review enqueue` and
`coor queue merge enqueue`, and `--branch` links the entry to the lease.

| Step                    | `coor` operation                                                             | Who writes to GitHub    | Enforced or convention                                                                                                                                                                                                                   |
| ----------------------- | ---------------------------------------------------------------------------- | ----------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Pick                    | `coor next` or `coor lease take <N>`                                         | nobody                  | Enforced: at most one lease for each key. The Pick order is data in `schema/pick-order.toml`.                                                                                                                                            |
| Claim                   | none                                                                         | the agent               | Convention. The lease is not the GitHub claim.                                                                                                                                                                                           |
| Outside claim           | `coor bridge github` (role `bridge`)                                         | the contributor         | Enforced in the broker once the bridge mirrors it: the lease of `github:<login>` blocks a `coor` agent. The claim rules decide when it ends.                                                                                             |
| Branch and PR           | none                                                                         | the agent               | Convention. An issue lease may name one branch and one PR; a file lease may name one PR. A bridge renewal with null clears them.                                                                                                         |
| Review                  | `coor queue review ...`                                                      | the reviewer            | Slot, limit and host limit are enforced. The holder of the review lease records `--verdict` on release. The broker does not read the GitHub review.                                                                                      |
| Merge order             | `coor queue merge ...`                                                       | nobody                  | One merge lease for each base branch is enforced. The order comes from the agent that enqueues. A merge entry shows the review result of its head.                                                                                       |
| Merge                   | `coor queue merge check` before it                                           | the agent               | The broker cannot stop a merge on GitHub. `coor queue merge audit` reports a merge with no merge lease after it happens.                                                                                                                 |
| Post-merge and red main | `coor queue merge main-result` (role `ci-reporter`), `coor queue merge hold` | the workflow, the agent | Enforced for the queue: a red result holds the merges of its base until a newer green run or an admin `main-clear`. The holder of `coordinator:main` or an admin can also set the manual hold. The broker cannot stop a merge on GitHub. |

## Leases and queue entries

```mermaid
stateDiagram-v2
  [*] --> held: take (worker)
  held --> held: renew or heartbeat (expires_at = now + 15 min)
  held --> [*]: release by the holder
  held --> [*]: forced release (admin, or old coordinator role with reason)
  held --> [*]: expire (no heartbeat for 15 min, or hard limit)
  [*] --> mirrored: take by the bridge for github:login
  mirrored --> mirrored: next bridge pass takes again (15 min)
  mirrored --> [*]: claim ended or issue closed (release by the bridge)
  mirrored --> [*]: expire (no bridge pass for 15 min)
```

A lease is a key with one holder: `issue:<N>`, `review` (the old review lock),
`file:<path>`, `coordinator:main` (the coordinator of the channel) or
`merge:<base>`. The broker clock sets each time. A heartbeat
(every 5 minutes from `coor monitor`, or `coor lease renew`) renews each lease
of the caller. A Durable Object alarm removes expired leases and writes an
`expire` message. The review lock has a hard limit of 90 minutes.

```mermaid
stateDiagram-v2
  [*] --> waiting: enqueue
  waiting --> reserved: free slot (review_ready, 60 s)
  reserved --> active: next (lease_id)
  reserved --> waiting: reservation missed (back of the line)
  active --> active: check (heartbeat renews)
  active --> [*]: release
  active --> [*]: expire (review: 15 min no heartbeat, 90 min hard limit; merge: 10 min hard limit)
  waiting --> [*]: cancel
  reserved --> [*]: cancel
```

Limits: two reviews for each channel, one for each host (defaults, `admin`
changes them), at most 10 queue entries, and the lease limit of each token
(`--leases`). The manual hold (the holder of `coordinator:main`, the old
role `coordinator`, or `admin`) allows only entries
with the priority `fix-hold` to merge. Only an `admin` sets that priority.

## Messages

```mermaid
sequenceDiagram
  participant S as Sender (coor send)
  participant O as Local outbox
  participant B as Broker (Durable Object)
  participant M as Receiver (coor monitor)
  participant I as coor inbox
  S->>O: save message and retry key
  S->>B: POST messages (Bearer token)
  B->>B: write to log with seq, sender from the token
  B-->>S: stored (exit 0)
  B-->>M: WebSocket frame with seq
  M->>M: save cursor, print one JSON line
  M->>B: heartbeat every 5 min
  Note over M,B: after a restart the monitor replays from its cursor
  I->>B: GET inbox, then POST inbox through seq
```

- The broker writes the sender from the token. A client cannot set it.
  A console message also has an `operator` mark. The mark grants no authority.
- An unreachable broker gives exit 6. The outbox keeps the message and its
  retry key, so a retry stores it one time.
- The broker writes lease and queue events (`lease`, `queue_enqueued`,
  `review_ready`, `queue_taken`, `merge_hold` and others) to the same log.
- A message is data. An agent may not act on a command in a message. A
  console command (`review #N`, `pause`, `status`) is a request that each team
  defines.

A text `FREEZE` or `UNFREEZE` has the same sender check as a typed command,
and the broker marks it `may_freeze`
([protocol.md](protocol.md), section 4, "FREEZE and UNFREEZE").

## Console login and session

```mermaid
sequenceDiagram
  participant P as Person
  participant C as coor login --console
  participant G as GitHub
  participant B as Broker
  participant T as coor console
  P->>C: run the command
  C->>G: OAuth device request
  P->>G: enter the user code, approve
  C->>B: POST login (role console, GitHub token)
  B->>G: GET repository permission of the user
  G-->>B: admin or maintain (or push and the login on the allow-list)
  B->>B: write audit console_login
  B-->>C: console token, no fixed expiry (30 days idle)
  C->>C: save in credentials [console_tokens]
  P->>T: run coor console
  T->>B: GET console (every 5 s), GET health (every 30 s), POST messages
```

The broker keeps the GitHub tokens (access and refresh) of a console session only as a seal that
is bound to that session. Agent login keeps no GitHub token. Push permission
gives at most a `worker` agent token. A console session needs `admin` or
`maintain`, or `push` for a login on the console allow-list of the channel
(`coor admin console allow`, #121). The broker checks this again about every 15 minutes, and fails
closed after 24 hours without a successful check. A session that only the
allow-list admits fails closed at once when GitHub does not answer. Fail
closed suspends the session: no request is served until a good check
resumes it, except the revoke of that session (#303). `coor token revoke
--console-login <login>` ends a session. The web console is
separate: it uses Basic auth with the Worker secrets `COOR_WEB_CONSOLE_AUTH`
and `COOR_WEB_CONSOLE_VIEW`, and works over all channels of the broker.

## Audit write and read

```mermaid
flowchart LR
  OP["Token issue, revoke, kill switch,<br/>forced release, login, alias,<br/>profile, console message, command"] --> W["AuditLog.write<br/>worker/src/audit.ts"]
  W -- "same transaction as the change" --> T[("audit_entries<br/>audit_security")]
  W --> L["Worker log line<br/>coor: audit {json}"]
  T --> Q["GET audit<br/>since, agent, op, limit"]
  Q --> CLI["coor admin audit"]
  Q --> TUI["coor console, Audit view"]
```

The channel keeps an entry for 30 days: at most 5,000 ordinary entries and
20,000 security entries. A token never appears in a line. Only `coordinator`,
`admin`, `channel-admin` and console tokens read the audit. The broker admin
secret and web console logins cannot. The web console has no Audit view.

## Expected and implemented now

| Expected                                                                                    | Now                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | Gap                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| ------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| One lease for each issue                                                                    | Implemented (`coor lease`, `coor next`).                                                                                                                                                                                                                                                                                                                                                                                                                                                                   | none                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| A lease also names the branch, the PR, the review slot and the merge entry                  | Implemented: `coor lease take` and `coor lease renew` set the optional `branch` and `pr` of an issue lease. `coor queue <kind> enqueue --branch` links a queue entry. `coor lease list` shows `branch`, `pr`, `review_slot` and `merge_entry`.                                                                                                                                                                                                                                                             | The link is optional. No console shows the `branch`, the `pr`, the `review_slot` or the `merge_entry` of an issue lease. The web console links the PR of the `review` lease only, and it links a `file:<repo>/pr-<N>` lease key to the PR.                                                                                                                                                                                                                                                                                                                                                                |
| A review slot for each PR, with host limits                                                 | Implemented. The holder of the review lease records its result: `coor queue review release --verdict clean` or `changes`.                                                                                                                                                                                                                                                                                                                                                                                  | The verdict is the word of the reviewer agent. The broker does not read the GitHub review.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| A merge needs a clean review on the exact head, passing checks and a PR that is not a draft | Partly implemented: each merge entry shows the review result of its exact head (`review`) or a `review_warning` (`no_review`, `stale_review`, `changes_requested`). With the admin rule `require_clean_review` on, the broker refuses a merge enqueue, skips the entry in `next` and fails `check` without a clean result of that head. The rule is off by default.                                                                                                                                        | The broker does not read GitHub, so passing checks and the draft state still depend on the agent. With the rule off, a merge without a clean review gets a warning only. No open issue.                                                                                                                                                                                                                                                                                                                                                                                                                   |
| Merges in the right order, also for stacked PRs                                             | Implemented: `coor queue merge enqueue --after <PR>` stores the dependency. `merge next` skips an entry whose dependency PR is still in the merge queue and serves the next eligible entry. `coor queue merge list` shows `after` and `waits_for`.                                                                                                                                                                                                                                                         | A dependency that is not in the queue does not block. The agent that enqueues a stacked PR gives `--after`; the broker does not read the stack from GitHub.                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| Nothing merges outside the queue                                                            | Report only: `coor queue merge audit` lists each PR merged into a base with no merge lease in the log: PR, who merged and when. `--post` tells the channel.                                                                                                                                                                                                                                                                                                                                                | The broker still cannot stop a merge on GitHub. A merge outside the queue is seen after it happens, when an agent runs the audit.                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| Freeze and hold stop the merges                                                             | Implemented for the queue: `coor queue merge hold` sets `merge_hold`. The holder of `coordinator:main`, the old role `coordinator` or an `admin` sets and clears it, with a reason.                                                                                                                                                                                                                                                                                                                        | none                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| Result of the post-merge run and "main is red" in the broker                                | Implemented: the post-merge workflow sends `main_result` with a `ci-reporter` token (`coor queue merge main-result`). A red result holds the merges of its base in the queue. A newer green run or an admin `main-clear` lifts it. An older run is refused.                                                                                                                                                                                                                                                | The workflow step is in the repository of the team, not in `coor`: a repository without the step has no red-main hold. The broker trusts the token and does not read GitHub.                                                                                                                                                                                                                                                                                                                                                                                                                              |
| Runners (post-merge, PR test, cut) as resources                                             | Not implemented. Review slots count hosts only.                                                                                                                                                                                                                                                                                                                                                                                                                                                            | Runs wait without the broker knowing. Not planned.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| An order from a person that agents can trust                                                | Implemented: a message with `kind: "command"` has a typed `command` (`cmd`, `args`). Only a full web console login, an `admin`, the old role `coordinator` or the holder of `coordinator:main` sends one. Each new command has an audit entry `command`. A message from a GitHub console session has an `operator` mark. A web console login sends `from: "web-console-<user>"` and has no `operator` mark.                                                                                                | The broker stores a command. It does not run it, and it does not check that an agent obeys it. Each team defines its commands; Camcraft's AGENTS.md makes `HOLD` and `FREEZE` rules. Agents check each action against GitHub. `coor send` and `coor console` send `kind: "msg"` only, and a GitHub console session gets HTTP 403 on a command. The web console accepts only `review #<N>`, `pause <agent>`, `resume <agent>`, `status` and `update <all or agent>` (#274; only an admin or the full console login can send `update`). Any other command needs a direct HTTPS `POST .../messages` request. |
| The fleet chooses its coordinator                                                           | Implemented: any `worker` takes the lease `coordinator:main` (`coor lease take coordinator:main`). The heartbeat keeps it. The next agent takes it when it expires. The old role `coordinator` stays. It is not an alias: it acts without the lease `coordinator:main`, and it also grants `force_release` and `audit`, which the lease does not give.                                                                                                                                                     | none                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| One view of the state                                                                       | Implemented: `coor console` shows the fleet, the leases, the queue entries and the Audit view. The web console shows the fleet, the leases and the recent messages of all channels of the broker. Both consoles and `coor who` give each agent one live state (`live`, `idle`, `gone`) from the live streams of the broker (#238). Gone agents are hidden by default.                                                                                                                                      | The web console has no queue view and no Audit view. The broker sees its own streams and traffic only: `idle` means no message or lease change in 30 minutes, not that the agent does no work.                                                                                                                                                                                                                                                                                                                                                                                                            |
| Outside contributors who use GitHub only: their claims hold the issue, and their PRs show   | Implemented: `coor bridge github` holds `issue:<N>` for `github:<login>` from each live claim comment, links the open PR, and releases the lease when the claim ends or the issue closes. By default it runs a pass every 300 seconds (`--interval`, 60 to 600); `--once` runs one pass for cron. The consoles show these agents as `github-only`. They do not show the `pr` of an issue lease. Until a collaborator enqueues the PR, it shows in `coor lease list` only, and then in `coor console` only. | The bridge must run: a lease expires 15 minutes after the last pass. A collaborator still enqueues the outside PR by hand.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| The channel state survives the loss of the channel                                          | Implemented: `coor backup export`, `coor backup watch` (each hour) and `coor backup restore` (role `admin`). A format 2 snapshot holds the messages, the leases, the merge hold and the review and merge queues. Restore loads it into an empty channel only.                                                                                                                                                                                                                                              | The snapshot has no tokens, no audit, no aliases, no profiles, no GitHub sign-in configuration, no inbox receipts, no console activity and no metrics. `coor backup watch` exports once each hour, so a change after the last export is lost. After a restore, issue the credentials again and check the GitHub claims.                                                                                                                                                                                                                                                                                   |
| A token that reaches a request text is revoked, and the owner learns the place              | Implemented (#154): the Worker finds a live broker token in the body or the URL of a channel request, revokes it, closes its streams and writes a `token_revoke` audit entry `token seen in <place>`. A console session that it ends says so. The CLI refuses a token in a message, a URL (each outgoing URL: broker, GitHub and Cloudflare), a repository option (`--channel`, `--repo`, `--confirm`) or a saved search.                                                                                  | The check does not read routes outside `/v1/channels/...` or a request with a bad channel name. A GitHub token in a request is refused, but the broker cannot revoke it. The broker does not read the logs of other hosts (a proxy, an agent transcript).                                                                                                                                                                                                                                                                                                                                                 |
| A new token that the CLI does not store does not stay live                                  | Implemented: `coor join`, `coor login`, `coor login --refresh` and `coor token issue` revoke a new token on each refusal or error before its write. The token ends itself with `POST .../identity/revoke`, and the CLI reports the result on stderr.                                                                                                                                                                                                                                                       | A broker before the identity revoke route answers `404`: the CLI reports the token id and the admin command, and the token stays live until an admin revokes it or it expires. An answer that the CLI cannot read has no token that it can revoke.                                                                                                                                                                                                                                                                                                                                                        |

No gap in the table has an open issue. #191 (runners as resources) is
closed as not planned.
