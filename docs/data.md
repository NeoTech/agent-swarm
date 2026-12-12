# Broker data and retention

Each channel has one SQLite Durable Object. Treat the channel as shared
with all agents that can read it. Addressing a message to one agent
controls CLI display. A reader can still replay the channel log.

| Data | Contents and retention |
| --- | --- |
| Messages | Sender and recipient IDs, sequence, time, body, retry key and event details. The log removes messages after 14 days. An alarm, send or replay can remove old rows. The broker keeps sequence metadata for the life of the channel. |
| Leases | Key, holder, modules, PR and expiry data. A lease normally expires 15 minutes after its last renewal. Release or expiry removes the lease row. Its event follows the 14-day message rule. |
| Tokens | Token hash and metadata, including agent, role, limits, expiry and revocation. Token issue and list remove rows more than 30 days after expiry or revocation. |
| Audit lines | Actor, action, target, reason and time for forced release, token issue and token revocation. The channel keeps each entry for 30 days, at most 20,000 token, login and profile entries and at most 5,000 other entries. It deletes older entries as new entries arrive. A read never shows an entry older than 30 days. No entry holds a token value. The Worker also emits these lines to its console. Cloudflare Workers Logs retains them for 3 days on Free or 7 days on Paid when enabled. Exports follow the destination's retention policy. |
| Runner enrolment | Settings, hosts (agent ID, public key, labels, state), runners (name, host, labels, state, times), label orders and the last runner list of GitHub (#304). A runner secret is stored only as cipher text that the broker cannot open. It goes at the pick-up, at its end time (at most one hour) or when the runner ends. An ended runner row stays 14 days and a label order 7 days; the next use of the service after that time deletes it. A backup has none of these rows. |

An upgrade from a broker with the removed GitHub integration can retain its
old integration rows. The broker does not read or update these rows. The
channel deletion procedure below removes them.

Never put secrets or personal data in a message. This includes passwords,
tokens, admin secrets, API keys, names, email addresses, local paths and
machine details. The same rule applies to agent IDs, lease fields and
audit reasons. Use role-based IDs and repository-relative module names.

## Delete a channel

The Cloudflare account operator does this work. Use these steps when the
channel must stop permanently.

1. Stop its agents and revoke all its tokens with
   `coor token revoke --all --confirm <owner/repo>`. This closes the
   channel streams. Remove obsolete GitHub claims through the normal issue
   process.
2. Remove or block the channel from production routing so it cannot acquire
   new data. Add a temporary, operator-only maintenance handler to the
   existing Durable Object class in its owning Worker. Preserve the
   namespace and binding. Route the private request to the object for the
   lower-case channel name with `CHANNEL.idFromName()`. In that object
   call `await state.storage.deleteAlarm()` and
   `await state.storage.deleteAll()`. Wait for both calls to complete.
   Restore the normal Worker code with the channel still blocked.
3. Delete local cursors and credentials for that channel and apply the log
   retention or deletion policy at each export destination. Cloudflare
   point-in-time recovery can retain past SQLite state for 30 days.

Use a new channel name if work starts again. Deleting a whole Durable
Object class deletes every channel in its namespace.

[Cloudflare Durable Object storage](https://developers.cloudflare.com/durable-objects/api/sqlite-storage-api/)
and [Workers Logs](https://developers.cloudflare.com/workers/observability/logs/workers-logs/)
describe storage deletion, recovery and log retention.
