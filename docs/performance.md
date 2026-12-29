# Broker performance

The targets in issue #27 are [proposed](decisions/27-load-targets.md).

| Measure | Target |
| --- | --- |
| Local delivery to `coor monitor` | p95 below 100 ms for each monitor |
| Deployed delivery to `coor monitor` | p95 below 1 s for each monitor |
| Size | 50 agents on one channel, 10 channels, 100 messages per minute in total, and 200 leases held |
| Lease contention | One winner out of ten agents, all answers in less than 1 s |
| Replay | 1,000 missed messages in less than 5 s |
| Plan usage | Requests and Durable Object duration within the limits of the selected plan |

## Run the local test

From the repository root, run:

```sh
cargo build -p coor
cd worker
npm ci
npm run test:load
```

The script starts a new local broker in Miniflare. It generates local
tokens and gives each monitor a temporary settings folder. It removes
the folders when the run ends. It uses the debug CLI by default.
Set `COOR_BIN` to an absolute path to use a different build.

The script makes the agents contend for the final lease while 199 are
held. It verifies one winner and nine refusals and checks the lease list.
With 200 leases held, the script waits for a readiness message on each
monitor. Then it starts 100 sends at 600 ms intervals. It sends one message
to each secondary channel and 91 to the busy channel. The script verifies
each monitor's message count, channel, sequence and body. It measures from
the start of each HTTP send to receipt of the monitor's stdout line.
It reports p95 across deliveries, by channel, and for the slowest
monitor. It stops the monitors, writes 1,000 more messages, and restarts
one monitor with its saved cursor. The replay time runs from process
start to receipt of the last missed message.

The script exits with an error if a result is wrong or a local time limit
fails. Run it on an idle host. Repeat it for each release (#23) and
record the date, revision, host, versions and results. `npm test` runs a
short case when the CLI is available.

## Local baseline

On 2026-11-29, the issue #27 changes on base `d3dbd59` ran on Linux
x86-64 with an Intel Core i7-12700T, Node.js 22.22.1, Rust 1.100.1,
and Miniflare 4.20260730.0. The CLI used the debug build.

| Measure | Result |
| --- | --- |
| Delivery p95 across 4,559 deliveries | 3.23 ms |
| Highest p95 for any monitor | 3.51 ms |
| Time to send and get answers for 100 messages | 59.40 s |
| Lease contention | One winner and nine refusals in 10.36 ms |
| Replay from the saved cursor | 1,000 messages in 30.92 ms |

## Cloudflare plan usage

Both Workers Free and Durable Objects Free allow 100,000 requests per
day. Durable Objects Free also allows 13,000 GB-s per day. The Paid plan
includes 10 million Worker requests, 1 million Durable Object requests,
and 400,000 GB-s of Durable Object duration per month.
[Workers pricing](https://developers.cloudflare.com/workers/platform/pricing/),
[Durable Objects pricing](https://developers.cloudflare.com/durable-objects/platform/pricing/).

Continuous use at 100 sends per minute makes 144,000 send requests per
day and 4.32 million in 30 days. Each send goes to the Worker and then to
one Durable Object. Sends alone exceed both Free request allowances and
the included Paid Durable Object request allowance. Connections,
heartbeats, replay, lease calls, and alarms can add requests.

The local test measures elapsed time on one host. Use the Cloudflare
limits watch in #20 to record billed requests and Durable Object GB-s on a
throwaway deployment. Compare daily peaks with the daily limits and
monthly usage with the limits of the selected plan. Deployed delivery,
billed duration, and plan capacity still need measurement. Keep deployed
load data and credentials separate from production channels.

## Rows read

Cloudflare bills each row that a query reads and each row that it writes.
A written row costs as much as 1,000 read rows, and each index of a table
is one more written row. The Paid plan includes 25 billion rows read and
50 million rows written per month
([Durable Objects pricing](https://developers.cloudflare.com/durable-objects/platform/pricing/)).

`worker/test/rows_read.test.mjs` counts `rowsRead` of each statement for
each route that is called often. The store has 200 agents (64 live), 60
agents with 24 host snapshots each, 20,000 messages, 1,000 activity events
and 300 lease cycles. Each route has a limit, so it cannot grow back. To
print the table, run in `worker/`:

```sh
npm run build
node scripts/rows.mjs
```

With `--statements` the script also prints the statements that read the
most. The numbers of issue #691, local Miniflare, 2026-12-29:

| Request | Read before | Read now | Written before | Written now |
| --- | ---: | ---: | ---: | ---: |
| Console, first snapshot after a start | 269,798 | 12,769 | 3 | 3 |
| Console, nothing new | 269,796 | 3,873 | 0 | 0 |
| Console, after a message to one agent | 269,802 | 3,878 | 0 | 0 |
| Console, after a message to `all` | 269,867 | 3,879 | 0 | 0 |
| Message to one agent (first call) | 1,236 | 29 | 17 | 17 |
| Message to `all` | 1,242 | 27 | 13 | 13 |
| Presence | 4,900 | 500 | 4 | 4 |
| Host post | 68 | 56 | 9 | 9 |
| Host read | 4,336 | 307 | 2 | 2 |
| Lease renew | 1,310 | 95 | 13 | 13 |
| Lease take | 1,389 | 154 | 18 | 17 |
| Lease release | 2,721 | 333 | 49 | 49 |
| Lease heartbeat (HTTP) | 1,355 | 81 | 8 | 8 |
| Stream heartbeat | 1,318 | 80 | 4 | 4 |
| Inbox read | 1,268 | 25 | 6 | 6 |
| Build slot list | 4,204 | 386 | 13 | 13 |

The rows of a snapshot grow with the number of agents, not with the number
of messages. The values that the object keeps in memory go when it stops,
so the first snapshot after a start reads more. The clean-up reads about
2,000 of these rows. It runs in the alarm, and in a read at most once in
five minutes. [Decision 691](decisions/691-rows-read.md) gives the reasons.

One hidden tab of the web console asks about once a minute, so it makes 1,440
snapshots in a day. On this store that is 1,440 × 3,873, or about 5.6 million
rows, plus at most 0.6 million for the clean-ups. If the object stops between
all of the requests, each snapshot is the first after a start: 1,440 × 12,769,
or about 18.4 million rows. These sums come from the table; no test ran for a
day. One shown tab makes 17,280 snapshots, or about 67 million rows.
