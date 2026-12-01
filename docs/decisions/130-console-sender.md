# Web console sender IDs

Status: proposed - waits for the maintainer.

## Choice

Use `web-console-<user>` as the sender of each new web console message.
Keep `web-console:<user>` as the audit name. Reserve the new prefix for
web console users. Keep the existing `web-console.` reservation.

Check the sender in the send path and in `MessageLog.append`.
The shared log check covers messages, leases, and broker events.
Use the CLI agent ID rule. In particular, refuse `all` as a sender.
An invalid sender gives a clean error before a message is stored.

Keep the existing read and backup support for stored colon senders.
Keep stored messages and their retry keys. When a web console user
retries a send, check both sender IDs for that user and return the
stored message if its nonce matches. If both IDs match, return the
message with the lower sequence number. Count only new fleet broadcasts
against the rate limit. Show each stored message in the web console.
Add a plain warning for an invalid sender.
Use text nodes for message data, including the warning display.

## Reason

Older CLI releases refuse a colon in the sender. A valid agent ID lets
these releases read new web console messages. The shared log check
prevents another send route from storing an invalid sender.
The separate audit name preserves the existing operator record.
The legacy retry lookup prevents duplicate messages if the response
is lost before an upgrade and the user retries after the upgrade.

## Dropped

- A CLI parser exception as the only fix. Older readers still refuse it.
- A change to stored sender IDs. This changes retry identity and can
  cause a duplicate message.
- Removal of legacy read support. This hides retained messages.

No new dependency or maintainer decision is needed.
