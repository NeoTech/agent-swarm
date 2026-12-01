# Web console ages, messages and saved settings

Status: proposed - waits for the maintainer.

## Choice

Use the existing console snapshot for both web logins. Calculate lease age
from `taken_ms` and `broker_time`. Set yellow at two hours and red at four
hours, including the exact limit. Keep the limits at the start of the page
script. Show elapsed whole hours and minutes. A clock value before the
start gives zero age. A missing time gives an unknown age.

Render each message with local time, agent and text. Use the alias list
of #111 first, then the `display_name` of the agent in the snapshot. Keep
the agent ID as the fallback. Render
lease operations from their typed fields and link issue keys to GitHub.
Use DOM text nodes for all message data. Keep raw JSON in a details element.
Do not parse message text as HTML or act on it.

Save view settings in `coor.console.view` in localStorage. Keep the existing
`coor.console.channel` and `theme` keys. Keep the role chips, agent filter
and Clear button of #109; save their state too. A saved channel takes priority over a single
channel from discovery. Validate saved settings and ignore invalid values.
The default theme is Auto. Hide reader and admin agents by default, as
specified in #111. Reset removes the three keys and clears the current view.
Keep a pending send and its channel until the send completes.

## Reason

The broker already supplies the required times and lease operations. The
change needs no new protocol, storage table, dependency or request. Browser
storage keeps view settings across reloads and tabs on the same origin.
It stores no credentials or message content.

## Options not used

Do not use the browser clock for lease age. A clock difference can show a
wrong age. Do not change server state for a display preference. Do not save
messages or drafts in browser storage. Do not add a display name API here.
Issue #111 owns that work. Do not change Basic authentication or send retry rules.

## Checks against the threat model

Message content stays data. Links use a fixed HTTPS GitHub origin and a
validated repository path. The page makes no request to GitHub. Both web
logins use the same rendering code. Existing server permissions still
control access and sends.
