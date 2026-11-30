# 69. GitHub device login request and diagnostics

Status: proposed - waits for the maintainer

## Chosen

Send the device request to `/login/device/code`. Keep `ureq::send_form`.
A local TCP test captures the request from the production HTTP agent.
It checks POST, the path, `Accept: application/json`, the form content type,
`Content-Length`, and the encoded body. A second test checks the token
request and form encoding. The captured request has no chunked body.

Show GitHub's JSON `error` and `error_description` on a non-success
response. Read at most 16 KiB. Remove control characters and limit each
field to 1024 characters. Keep the HTTP status when the body is invalid or
cannot be read. Do not show other fields or the broker response body.
Keep the existing `Retry-After` message for HTTP 429.

Accept `gho_` and `ghu_` user access tokens in the CLI and Worker.
Keep the GitHub app and repository access checks before token issuance.
Refuse both token forms as login aliases. This prevents a user token from
entering the agent name or audit log through an alias.

## Why

The CLI used `/device/code`. GitHub documents `/login/device/code`.
The local wire test confirms that the current form sender uses the required
content type and a body with a known length. The endpoint path differs
from the documented request. A live check is still required to confirm
that this fixes the reported HTTP 422 response.

GitHub documents `gho_` for OAuth access tokens and `ghu_` for GitHub App
user access tokens. Token expiry alone does not determine the app type.
The broker must still verify that the configured app owns the token.

## Dropped

- Replace the form encoder or HTTP agent: the local capture shows the
  required form encoding and body length.
- Accept any GitHub token prefix: installation, refresh, and personal
  access tokens are not device-flow user access tokens.
- Print the full error body: other response fields are not needed.
- Use a live account in tests: local mocks test the request without real
  credentials or changes to a Cloudflare account.

## Sources

- [GitHub OAuth device flow][device]
- [GitHub token prefixes][prefixes]
- [GitHub App user access tokens][user-tokens]

[device]: https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/authorizing-oauth-apps#device-flow
[prefixes]: https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/about-authentication-to-github
[user-tokens]: https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/generating-a-user-access-token-for-a-github-app
