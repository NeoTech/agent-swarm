# Separate web console logins

Status: proposed - waits for the maintainer.

## Choice

Accept one `user:<sha256 hex>` entry per line in each web console secret.
Keep single-line secrets valid. Accept LF and CRLF line endings. Ignore
empty lines. A malformed line grants no access. Other valid lines still work.
Keep the existing user name rule and complete hash comparison.

A user name must occur in only one secret. If a valid entry for the name
occurs in both, use read-only access with either valid password. Match the
name independently of the password to prevent write access through the
full secret. A removed entry grants no access on the next request.

Set both the message sender and audit actor to `web-console:<user>`, as
requested in #113. Permit this reserved sender form in the CLI reader,
backup restore and message schema. Keep it out of agent IDs and message
destinations. Keep support for older `web-console.<user>` messages.
The existing reservation of the `web-console.` agent namespace stays.
Each user's identity keeps retry keys and audit records separate.

Check each configured credential line for message leaks. Checking only the
whole multi-line secret would permit a message with one credential line.
No password, Basic header or hash goes to the channel object.

## Options not used

Do not add the optional CLI secret editor in this change. The Cloudflare
secret editor supports the required format without new API operations or
credential storage. The admin guide gives the setup and removal steps.
Do not add sessions, a new credential table or dependencies.

## Checks

Use generated passwords and local Miniflare. Test two full users, two
read-only users, overlap with different passwords, removal, malformed
lines, per-user senders and audit actors, retry keys and secret refusal.
Test CLI message parsing and backup restore for the reserved sender form.
No real Cloudflare account or user credential folder is used.
