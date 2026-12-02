# One strict percent-decoder and one URL builder for the CLI token check

Status: proposed (taken by an agent, #244).

## Chosen

- **Strict decode.** The CLI URL check (`cli/src/url_check.rs`) decodes a
  percent escape only when `%` has exactly two hex digits after it (`0-9`,
  `a-f`, `A-F`). Before, `u8::from_str_radix` also took a sign, so `%+c`
  became the byte `0x0c`. The broker keeps `%+c` as text. A URL with
  `%+c` and the encoded rest of a token (`oor1.…`) passed the CLI check, but
  the broker saw the token and revoked it.
- **One URL builder.** `Endpoint::health_url`, `Endpoint::http_url` and
  `Endpoint::stream_url` return `Result`. Each one runs the token check on
  the full URL before it returns it. Thus each request path (the channel
  routes, `Client::replay`, `health`, the login and `Stream::connect`)
  cannot skip the check. `Stream::connect` builds its URL before the TCP
  connection. `Client::replay` builds its query through `Client::url`.
- **Fail closed.** A URL with a token form gives `CoorError::Usage` (exit
  code 2), and no request leaves the machine. `Outbox::open` uses the same
  checked URL as its key, so the key of an existing outbox does not change.
- **Worker.** The doc-comment typo in `worker/src/token_leaks.ts` is fixed.
  `reports` is exported for its new tests (`token_leaks_reports.test.mjs`):
  the split above 512 tokens, and `%+c` as text in `urlForms`.

## Why

- The WHATWG URL standard (percent-decode) decodes only `%` with two ASCII
  hex digits. The CLI check must read the URL as the broker reads it, or a
  URL can pass the client and still put a token in a request line.
- A check in each caller can be forgotten (#241 re-review found four). One
  builder that returns only checked URLs removes this class of bug.

## Dropped

- **A check in each caller.** This is the old design. It let four paths
  skip the check.
- **A second unchecked builder for the outbox key.** Not needed: the checked
  URL is the same text, and a token in the endpoint should fail closed.
- **Replace `+` with a space in the CLI decode**, as the broker does in a
  query. A token form has no `+` and no space, so this does not change
  the result. The CLI keeps its decode simple.
