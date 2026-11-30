# 80. Minimum scope for GitHub sign-in

Status: proposed - waits for the maintainer

## Chosen

Request an empty OAuth scope by default in `coor login` and `coor join`.
Use the user token with `GET /repos/<owner>/<repo>`. Require an exact
repository name match. Keep the app token check before the access check.
Refuse redirects, failed checks and unknown permissions.

Give an account with `permissions.push: true` at most the worker role.
Public read access does not prove collaborator access. Refuse public
accounts without push access, even when they request a lower role.
For private repositories, keep the sender role when the response has
`private: true`, `permissions.pull: true` and `permissions.push: false`.
This replaces the repository list check in decision 43.

Add `coor login --private-repo` to request `repo` for one selected channel.
Require the option again on refresh. Do not save it in settings or retry
with a larger scope automatically. Use manual setup for private channels;
`coor join` keeps the empty scope.

## Why

An empty scope can read public repository information. It removes the
repository permission request from a new public-channel sign-in. The
user-token response gives the account's push permission. Public visibility
alone gives pull permission, so it must not grant channel access.
Private repository information needs the broader OAuth scope. The option
makes this request explicit. GitHub does not limit `repo` to one channel.
Earlier OAuth grants can still affect the authorization page.

## Dropped

- Request `repo` or `public_repo` for each sign-in. These scopes grant
  repository write permissions that public access checks do not need.
- Use public pull permission as proof of membership. This grants access
  to accounts that can only see the repository.
- Increase scope after a failed check. A refusal does not prove that the
  user wants to grant more permissions.
- Read all repository pages. One repository check has a fixed request cost.

## Verification limits

Local tests use generated fake secrets and a mock GitHub API. No live
GitHub authorization page or Cloudflare account was used. A live sign-in
must still confirm the authorization page and account permissions.

## Sources

- [GitHub OAuth scopes][scopes]
- [Get a repository][repository]
- [Check an app token][app]

[scopes]: https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/scopes-for-oauth-apps
[repository]: https://docs.github.com/en/rest/repos/repos#get-a-repository
[app]: https://docs.github.com/en/rest/apps/oauth-applications#check-a-token
