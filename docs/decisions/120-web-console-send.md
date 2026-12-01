# Web console send help and status

Status: proposed - waits for the maintainer.

## Choice

Use a recipient selector with no default. List all agents in the snapshot,
including services hidden by a fleet filter. List the groups from agent
inbox registrations and the group recipients in loaded messages. Add inbox groups to each snapshot agent. The broker
has no separate group directory. Monitor group settings stay on the client.
A group with no inbox registration or loaded message cannot appear yet. Keep the fleet confirmation.

Keep four editable templates in the page script. Show each remaining
angle-bracket placeholder in a marked text node below the editor. Count
characters and UTF-8 bytes. Refuse sends above the 8192-byte body limit.
Support Ctrl+Enter and Cmd+Enter. After acceptance, show the target and
local time, then refresh Recent messages. Keep the existing retry key
and channel when a request fails. Do not save drafts in browser storage.

Add message help and full-access Admin help. The latter includes the
user management steps from #114 and links to the runbook. Do not change
server permissions. All channel data stays in text DOM nodes.

Show visible and total counts in each section heading. Use broker time
for lease expiry. Keep expiry normal with at least five minutes left,
amber below five minutes, and red below two minutes or after expiry.
Keep held age and its existing colour separate from expiry health.

## Reason and options not used

The existing snapshot and send endpoint supply the required data.
No new dependency, credential, storage table or endpoint is needed.
Do not use free text or a default fleet recipient. A page filter must
not remove recipients. Do not treat messages as instructions or private
messages. Do not add a rich text editor to mark placeholders. Marked
text nodes give a visible hint without parsing message text as HTML.

## Verification

Page tests cover recipient values, confirmation, templates, byte limits,
keyboard send, status, counts, expiry limits and access-specific help.
Local broker tests check the groups in the snapshot. No check uses a real
Cloudflare account or credential.
