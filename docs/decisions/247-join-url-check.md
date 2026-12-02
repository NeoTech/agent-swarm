# 247: One checked builder for each outgoing URL of the CLI

Status: taken by the agent (Autonomous Work Law). The maintainer can change
it.

## Problem

`coor join` built `https://raw.githubusercontent.com/<repo>/HEAD/.coor.toml`
without the token check of #244, and `Channel::parse` accepted a repository
name of the token form. A token in that URL goes into the logs of GitHub and
of each proxy. The GitHub device flow, the GitHub release check and the
Cloudflare API calls of `coor install` also built URLs outside the checked
builder.

## Decision

- `url_check::checked_url` is the one builder of an outgoing URL.
  `Endpoint` (the broker routes) calls it. The join discovery, the GitHub
  device flow (`login::github_request`), the release check, the Cloudflare
  API call (`cf_api::Api::call`) and the broker URL of `coor install`
  (`cf_calls::broker_url`) call it too. A URL with a token form, raw or
  percent-decoded, gives exit code 2 before any connection.
- `Channel::parse` refuses a name with a token form (`HoldsToken`). The
  broker already refuses such a name with `bad_channel`, so no valid stored
  setting or old client loses a channel. The error text does not echo the
  name.
- A source test (`url_paths_tests::each_outgoing_url_comes_from_the_checked_builder`)
  reads each CLI source file. It refuses a URL literal that does not go to
  a builder, a request call with a literal URL or a `format!` argument, and a
  `let url` binding that does not come from a builder. The `ALLOWED` list
  names each other URL text with its reason (an error text, a base that a
  builder takes, a compare).

## Dropped

- A `CheckedUrl` type for each request call. It changes each caller of
  `Endpoint` for the same result; the source test keeps new code on the
  builder with a smaller change.
- A `token form` vector in `schema/channel-names.txt`. The Worker channel
  rule (`parseChannel`) does not refuse it; the Worker refuses it later, at
  the route (`bad_channel`). The shared vectors stay the syntax rule only.

## Not covered

`gh api graphql` (`claim_signs.rs`, `bridge.rs`) sends the repository in a
POST body to a fixed GitHub URL through the GitHub CLI. The CLI builds no URL
there.
