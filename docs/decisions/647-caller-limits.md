# Each caller has its own limits

Issue: #647. Status: taken alone, the maintainer reviews later.

## Chosen

- **A login counts for its caller before the broker asks GitHub.** All GitHub
  checks use the one OAuth app of the broker. Thus each check counts, with each
  result, and the logins in progress count too. If the broker knows the GitHub
  account, the login counts for the account: 20 in one minute. It knows the
  account from the live coor token of a refresh, or from an earlier check of
  the same GitHub token (an isolate keeps the hash of the token in memory).
  Each other login counts for its address.
- **The limits of an address.** A Worker isolate accepts 240 logins in one
  minute, 20 refused logins in ten minutes and 20 logins without an answer of
  GitHub in one minute. A login in progress counts as refused until its result.
  A check that never ends stays in the count. An IPv6 address counts as its
  `/64` network. An outage has the short window, so people can log in soon after
  it.
- **The channel also counts for each account**, 20 logins in one minute, because
  a channel is one object and a broker has many isolates.
- **A console session can ask for 10 renewals in one minute.** Each one can make
  GitHub checks.
- **Only a verified sign-in makes the storage of a channel.** The class in
  `worker/src/channel_entry.ts` makes the tables for the admin secret, a web
  console login and the local test identity. A token cannot be good in a
  channel with no tables, so it gets `401` and nothing is stored. An object
  with empty storage ceases to exist when it shuts down (Cloudflare Durable
  Objects docs, "Access Durable Objects Storage").
- **Answers with no channel are counted together.** Each isolate stores them
  one time in a second. A metrics read stores them first.
- **One account has half of a channel table.** 256 live tokens and 256 agent
  profiles. An account that has more from an older version counts as 256 for
  the channel limit. Thus the other accounts have space at once, and no token
  is revoked.
- **A reserve of 128 places in each table.** Only an account with less than 16
  rows, and an agent of no account, can use it. The real limit: two accounts can
  fill 384 places, then eight more accounts can have 16 each. Ten accounts can
  fill a table. An admin can then remove profiles and revoke tokens. Larger
  accounts from an older version count as at most 384 together, so a channel
  that two accounts filled has space at once.
- **A profile that only a login made can go.** At a limit, the broker deletes
  such profiles of agents with no live token, name, text or group, and with no
  owner that an admin set. Each removal has an audit entry. Below the limits
  nothing goes. The new column `owner_set` keeps the owners of an admin. For a
  table of an older version the audit history (30 days) gives them; an older
  change of an owner has no record, so the broker cannot know it.
- **An admin removes a profile** with `coor admin profile remove`. The route is
  `DELETE .../profiles?agent_id=<agent>`, and the broker feature is
  `profile-remove`.
- **Each call that writes counts.** The limit is 240 in one minute for each
  token, plus its message limit. The counts are in memory, so a count writes
  nothing. A call that stops work or removes access counts, but it is never
  refused: a caller at its limit can always stop things. The list is in
  `docs/protocol.md`, section 13. A merge hold on top of a hold has the normal
  limit: it stops nothing more, and each hold writes a message.
- **The public health limit is 2400 in 20 seconds for one address.**
  The CLI checks health before most calls, and many agents can share one
  address. All requests share one probe, so an answer costs little.

## Why

Each limit has one owner: an address, an account or a token. The work of one
caller does not change what the others can do.

## Measured

60 agents with the real CLI, one channel, one minute, one address, on a
loopback broker. Each agent opened a monitor, took, renewed and released a
lease, sent two messages and waited in the build line.

| Limit | Most in one minute | Limit in one minute | Part |
| --- | --- | --- | --- |
| calls that write, one token | 21 | 300 | 7 % |
| public health, one address | 180 | 7200 | 3 % |
| profiles of one account | 60 | 256 in all | 23 % |
| live tokens of one account | 60 | 256 in all | 23 % |

No call got `429`. A person approves each GitHub login in a browser. A test logs
in 60 accounts from one address in one minute:

| Limit | Most in one minute | Limit in one minute | Part |
| --- | --- | --- | --- |
| logins of one address | 60 | 240 | 25 % |
| GitHub checks of one account | 1 | 20 | 5 % |
| refused logins of one address | 0 | 20 in 10 minutes | 0 % |

## Dropped

- A limit of the GitHub checks for the whole channel or broker. The work of one
  caller would then change what the others can do.
- A smaller share for each account. It gives less space to a real fleet, and a
  small number of accounts can still fill the table.
- A list of known channels at the edge. A channel of an older version can be
  absent from the channel directory, and its tokens must work.
- The message limit (60) for all calls. A coordinator that releases 32 leases
  and tells the fleet would come near it.
- A revoke of the tokens above the share of an account. It would stop agents
  that work now.

## Validation

`worker/test/caller_limits.test.mjs`, `caller_tables.test.mjs`,
`console_renewal_routes.test.mjs` and `profile_remove_cli.test.mjs`.
