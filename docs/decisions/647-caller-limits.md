# Each caller has its own limits

Issue: #647. Status: taken alone, the maintainer reviews later.

## Chosen

- **The login counts for one account.** The broker asks GitHub first. Then it
  counts the login for the GitHub account: 20 in one minute. A refresh counts in
  the same way.
- **A login that GitHub refuses counts for its address.** A Worker isolate
  accepts 240 logins in one minute from one address, and 20 refused logins in
  ten minutes. An IPv6 address counts as its `/64` network. An outage of
  GitHub and a missing permission do not count.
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
- **A profile that only a login made can go.** At a limit, the broker deletes
  such profiles of agents with no live token, name, text or group. Below the
  limits nothing goes.
- **An admin removes a profile** with `coor admin profile remove`. The route is
  `DELETE .../profiles?agent_id=<agent>`, and the broker feature is
  `profile-remove`.
- **Each call that writes counts.** The limit is 240 in one minute for each
  token, plus its message limit. The counts are in memory, so a count writes
  nothing. A call that ends a lease, a queue entry or a token counts, but it is
  never refused: a caller at its limit can always stop its work.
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

No call got `429`. A person approves each GitHub login in a browser, so the
login limits have no measured load.

## Dropped

- A list of known channels at the edge. A channel of an older version can be
  absent from the channel directory, and its tokens must work.
- The message limit (60) for all calls. A coordinator that releases 32 leases
  and tells the fleet would come near it.
- A revoke of the tokens above the share of an account. It would stop agents
  that work now.

## Validation

`worker/test/caller_limits.test.mjs`, `caller_tables.test.mjs` and
`profile_remove_cli.test.mjs`.
