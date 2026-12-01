# GitHub metadata for live leases

Status: proposed - waits for the maintainer.

## Choice

Use the browser to read public issue and PR metadata from the GitHub REST API.
Use one cache for the Fleet table and the Leases section. Store each answer
for 10 minutes in localStorage. The cache key contains the repository and
number. Keep an in-memory cache when localStorage is not available.

Read issue keys, file keys that name a PR, and the PR number of a review lock.
Do not read references from recent messages. Read requests in sequence. Check
the current live leases before each request. Set a 10-second request timeout.

Show a short title with the full title on hover. Show label chips with GitHub
colours. Put priority labels first. Use text nodes for all GitHub text. Accept
only six hexadecimal digits for a label colour.

On HTTP 403 or 429, stop all metadata requests. Save the pause across reloads.
Use the later of the rate reset, Retry-After, and a one-minute minimum pause.
When headers are absent, use the one-minute pause. Cache missing, invalid,
and failed answers for 10 minutes. Show the plain key without an error.

## Reason

This follows the requested public API approach. It needs no new credential
or broker API. Requests omit credentials and referrers and refuse redirects.
The page policy permits connections to api.github.com and the broker only.
Sequential requests stop new calls as soon as GitHub reports a rate limit.
The negative cache prevents repeated calls for private repositories.

## Alternatives not used

Do not add a broker proxy or GitHub credential. These add secret handling and
server work. Do not fetch message references. These increase API use without
showing current work. Do not retry failed metadata on each console refresh.

## Checks

Stubbed browser tests cover shared requests, reloads, expiry, priority order,
review PRs, safe text and colours, disabled storage, missing metadata, and
rate-limit pauses. Local Worker tests check the page connection policy.
No test needs GitHub or a Cloudflare account.

## Public sources

- [GitHub issue REST API](https://docs.github.com/en/rest/issues/issues#get-an-issue)
- [GitHub REST API rate limits](https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api)
