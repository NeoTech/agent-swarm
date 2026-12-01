# Console owner feedback

Status: proposed - waits for the maintainer.

## Choice

Use native HTML details for the five console sections. Save their states
in a separate localStorage entry. Start Recent messages and Admin help
closed. Keep the other sections open. Reset view removes this entry.
Navigation opens a section before it scrolls to the section.

Use DOM text nodes for JSON tokens and role tips. Do not insert message
text as HTML. Keep the generic role tips in `worker/src/role_help.json`.
A test checks each tip against `docs/permissions.md`.

Keep lease age thresholds in `worker/src/lease_age.json`. The Worker build
embeds this table for the web page. The Rust CLI includes the same file.
Work uses 3 h and 5 h. Research uses 4 h and 8 h. Review, other short kinds,
and unknown kinds use 1.5 h and 3 h. Age tips show these thresholds.
The lease expiry colours keep their separate heartbeat health meaning.
Share the available grid width between title and label columns. This keeps
the title visible when age text and labels fill a narrow desktop cell.

Read `/health` when the page loads and each 30 seconds. Compare version,
commit and deployment time with the first response. Show a reload link
when any of these fields changes. A deployment with the same version can
still change the Worker secrets. Show health errors and retry them.

Fill the template name from the console login. Select each remaining
placeholder for replacement. Tab selects the next placeholder. If a
placeholder remains at Send, show an inline warning and ask for confirmation.
Keep the existing nonce when a send needs a retry.

## Other options

Do not use separate web and terminal age constants. They can diverge.
Do not use HTML strings to colour message data. They can permit script
injection. Do not reload the page without an operator action. That can
remove a draft or an unconfirmed send.

## Existing behaviour

Lease renewals and HTTP and WebSocket heartbeats already update Last seen.
Commit `de5c844b` added these updates. Commit `7e776429` removed heartbeat
activity events and kept the updates. Local Miniflare tests now check them.

No new dependency or protocol change is required. No maintainer decision
is required for these presentation changes.
