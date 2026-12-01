# Admin console and durable inbox

Status: proposed - waits for the maintainer. The 15-minute life and the
rule "do not store the OAuth credential" are replaced by
[decision 154](154-console-sessions.md).

## Choices

Use `admin` and `maintain` repository permissions for console access.
A `push` permission does not prove that the user can administer the fleet.
The Worker checks GitHub at each issue and refresh. Use a separate console
role with a 15-minute life. Keep revocation in the existing token table.
Do not store the OAuth credential. Store console credentials separately
from agent credentials in the same private credentials file.

Keep channel messages as data. The verified GitHub operator mark supplies
identity only. It does not authorize an agent action. Reject a client
operator mark. Audit console login and each new console message.

Use `coor console` behind the `console` build feature. Use Ratatui 0.30.2
with Crossterm 0.29. Both use the MIT licence. The default agent build has
no terminal dependency. Ratatui documents Rust 1.88 as its minimum version.
The CLI requires Rust 1.89. Use the same portable source on Linux, macOS
and Windows. Do not add a separate binary.

Use one channel per session and a bounded HTTPS snapshot every 30 seconds.
The existing log supplies paged message, lease and queue events. Persist
connection events separately to preserve existing monitor output. Use the
existing metrics, with a specific 429 counter. Run network calls outside
the input loop. Refuse agent WebSocket access for console credentials so
that console refresh cannot leave an old stream open.

Use an explicit inbox acknowledgment after successful output. Keep one
read and delivered position per agent. Store messages in the existing
14-day log. On a first monitor run, include unread direct messages through
an optional replay field. Keep the saved cursor on later runs. Report
retention gaps. Cap unread counts at 100 plus a flag to limit row reads.

Require terminal confirmation for a fleet broadcast. Permit six console
broadcasts per channel per minute across sessions. Keep normal per-token
send limits and the existing retry key and private outbox.

## Alternatives not selected

A normal admin token has powers that a console does not need. A CLI-only
check cannot secure the feed. A long-lived console token keeps access too
long after a permission loss. A separate message store needs another
retention and retry design. A read mark before output could lose an unread
page. A new WebSocket event protocol needs another replay cursor and stream
lifecycle. A multi-channel console needs separate permission checks.

## Sources and verification

Use the existing GitHub OAuth and repository REST API checks and Cloudflare
Durable Objects SQLite. Terminal API sources:
[Ratatui installation](https://ratatui.rs/installation/) and
[terminal setup](https://docs.rs/ratatui/0.30.2/ratatui/init/index.html).
No coordination-tool code is used. Tests use generated credentials, local
SQLite, Miniflare and loopback HTTP. They do not use a Cloudflare account.

The cost estimate and operational limits are in
[the console guide](../console.md#cost-and-limits). The change does not prove
production billing or terminal behavior on every supported platform.

Console identities use `gh-<account>.console`, with an optional alias of at
most 32 characters. This namespace is reserved for console login. It keeps
operator messages separate from an agent login for the same GitHub account.
