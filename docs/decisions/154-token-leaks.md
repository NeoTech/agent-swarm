# A token in a request: find the place, revoke, say why

Status: taken by an agent (#154, second part). The maintainer approved the
proposal of #154 ("Looks ok", 2026-12-02). The agent chose the means below.

## What the search found

A read of each path that a console send uses found no place where coor
writes a console token or a GitHub token to a log:

- `coor send` and the console refuse a message with a token form before the
  send (`cli/src/message.rs`, `check_body`). The Worker refuses it again
  with `400` (`worker/src/index.ts`), and the message log refuses it a third
  time (`worker/src/log.ts`).
- Each error text from the broker, from ureq and from the WebSocket client is
  scrubbed of the caller's token. The CLI never puts a token in a URL.
- The Worker logs no request header and no request body. Each audit line
  goes through `scrubTokens`. A refusal does not repeat the text.

Thus the token of the case in #154 did not come from a coor log. Other
hosts can still hold a token: a proxy log, the shell history, the transcript
of an agent. The broker cannot read these. It can see the next step: a
request that carries the token text. The comment of 2026-12-01 on #154 also
found that the 19:30 UTC case was an expiry, not a revoke.

The search found these smaller paths. This change closes them:

- `coor lease release --reason <text>` put the text in the URL with no
  token check. A URL goes into each proxy log and the request log of the
  host. Now the HTTP client refuses each URL with a token form (exit code 2).
  No request leaves the machine.
- The console saved its search text in `console.toml`, a file that is not
  private. A search text with a token form is no longer saved.
- An outage marker id could have the form of a GitHub token. It is refused.
- The comment of `authHeader` said that the internal header holds only the
  hash. It also holds the seal key of a console session (decision 154).

## Chosen

- **Leak check at the edge.** Before each channel route, the Worker reads a
  copy of the body (at most 16 KiB) and the URL. This read is before
  authentication, so it never holds more. A backup restore body (up to
  8 MiB, admin only) is checked after the channel object answered the
  restore and did not refuse the caller (`401` or `403`), from the text that
  the route already read. The read buffer grows with the bytes that arrive,
  never with the declared `Content-Length`. The check finds each text of the
  broker token form, also in the parsed JSON when the body has an escape
  (`\u0063oor1` cannot hide one) and in the URL after each run of percent
  escapes is decoded byte by byte as `URLSearchParams` does (a bad UTF-8
  byte such as `%ff` becomes U+FFFD and does not hide an encoded token next
  to it). The number of texts has no cap. The Worker sends the token id and
  the SHA-256 hash of each text to the channel object, in reports of at most
  512. A body of 16 KiB holds at most 248 texts, so the URL and the body of a
  usual request go in one report and the sender is checked before any
  revoke. A method outside the usual set is `OTHER` in the place text. It
  never sends or logs the text. The `Authorization` and `X-Coor-Refresh`
  headers carry a token on purpose and are not read.
- **Revoke with a reason.** For each hash that matches a live token, the
  channel object revokes the token, in one storage transaction with its
  audit entry, with the actor `broker (leak check)`,
  writes a `token_revoke` audit entry with the reason
  `token seen in the <URL|body> of <METHOD> /<route>[ sent by <agent>]`, and
  closes the streams of the token (`4401`). The place text is built from
  fixed words. The object reads the report again and refuses any other place
  text. The sender is named only when its Bearer token is live, so a request
  cannot write a false name.
- **The console says why.** A console session that the check ends gets
  `session ended: revoked by broker (leak check): token seen in <place>`.
  This is the existing form of decision 154, so the CLI needs no change.
  The issue asked for `session revoked: token seen in a log (<where>)`. The
  broker sees a request, not a log, so the text says "seen in" the request
  part.
- **Agent tokens too.** The check does not depend on the role. A `worker`
  token in a request is revoked the same way (item 4 of #154).
- **No new power.** A caller can revoke a token only with its full text. A
  holder of that text can already use the token. A text that is not a live
  token of the channel changes nothing and is not named.

## Dropped

- **Scan the Cloudflare logs.** The broker has no read access to Workers
  Logs or Logpush, and the logs hold no token (see above).
- **Revoke a GitHub token.** A `gho_` token in a request is refused as
  before. The broker cannot revoke it, and it cannot check that the text is
  a real token. GitHub secret scanning covers the places that GitHub scans.
- **Check only at each refusal site.** Each route refuses token text in its
  own place. One check before the routes covers each route, also a future
  one, with one code path.
- **A cap on the token texts of a request.** A cap of 8, then of 32, let
  fake texts hide a live token (reviews of PR #241). Reports of at most 512
  texts close the class for each body size.
- **Read 8 MiB before authentication for a backup route.** Any caller could
  make the Worker hold and scan 8 MiB. Only an admitted restore is read past
  16 KiB. A refused caller with a body over 16 KiB is not checked: its body
  is not stored.
- **`decodeURIComponent` on each run of escapes.** One bad byte in a run
  threw and left the whole run, with an encoded token, undecoded.
- **Refuse the request after a revoke.** The route answers as before
  (`400` for a token in a text). The revoke is the new effect.
- **Move the refresh token out of `X-Coor-Refresh`.** A header is not in a
  request line or a default log. A body would make the leak check revoke the
  token that the refresh replaces. Old clients send the header.

## Limits

- The check runs only on `/v1/channels/<owner>/<repo>/...` with a good
  channel name. `/health`, `/metrics` and `/console` have no channel token
  table.
- A token of a different channel is not a live token of this channel. It is
  refused, not revoked.
- The revoke fails open: if the report to the channel object fails, the
  Worker logs the error name and the route goes on. The route still refuses
  a text with a token form, so nothing is stored.
- An outage marker id with a GitHub token form is refused at `begin` only.
  A marker from before this change can still end.
- WebSocket client frames hold only `subscribe` and `heartbeat` with numbers.
  They are not checked.

## Sources

RFC 6750 (Bearer tokens), RFC 3986 (percent-encoding), the Fetch standard
(`Request.clone`), FIPS 180-4 (SHA-256) through the Web Crypto API,
Cloudflare Workers and Durable Objects docs. Tests use node:sqlite and
Miniflare with a fake GitHub API. They use no Cloudflare account.
