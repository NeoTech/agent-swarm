# Web console access

Status: proposed - waits for the maintainer.

Use the simple HTTP Basic auth option requested in #105. The deployment
owner sets two optional Worker secrets. Each has the form
`user:<sha256 hex of the password>`. One grants view and send access.
The other grants read-only access. Either alone enables the page. A shared
credential in both secrets has read-only access. Refuse an empty password
or a malformed secret. User names use a bounded lower-case ASCII form.

These credentials grant access to all channels on this broker. The page
requires an explicit channel name. This avoids a channel registry or a
new data model. This access rule needs maintainer confirmation. Use a
separate broker when channel permissions differ.

Use the existing console snapshot and message routes. Forward a validated
internal credential, never the Basic header or password, to the channel
object. The object checks console scope again. Use the existing message
log, retry key, fleet broadcast limit and audit transaction. Set the sender
to `web-console-<user>` and the audit actor to `web-console:<user>`.
A browser retry keeps its nonce until storage succeeds. A page close loses
a pending draft. This version does not add a browser outbox.

Serve one HTML document with plain JavaScript. Poll each 5 seconds.
Render channel data as text. Keep no credential in JavaScript or URLs.
HTTPS is mandatory. Store password hashes only in Worker secrets.
The threat model records password reuse and forged requests as accepted
risks. This version adds no sessions, cookies, CSRF tokens or lockouts.

Do not add an OAuth exchange, frontend framework, build step, channel
registry or new database table. These add setup and maintenance beyond
the requested scope. The existing GitHub console login stays available.
No dependencies are added. Tests use generated credentials and Miniflare.

Reserve the `web-console.` and `web-console-` agent namespaces. Refuse
existing agent tokens in these namespaces. An admin must revoke them and issue tokens with new
agent names. This prevents an agent from using a web sender identity.
When web access is disabled, existing channel routes keep their normal
401 response to Basic credentials. Only `/console` returns 404.
