# 43. GitHub device login

Status: proposed - waits for the maintainer

Use a configurable GitHub OAuth app and enable its device flow. Use a
development app for the first live test. Move to an organization-owned app
when it is ready. The change will only require new Worker configuration.
Keep the OAuth client secret in the Worker to check that GitHub issued each
access token for the configured app.

Set the login token lifetime to 30 days. Keep 90 days as the default for an
admin-issued token. Drop the 90-day option for login tokens to limit the time
that a credential can be used after a permission change.

Use GitHub's explicit repository access list. Give a worker role to a
verified account with push access, subject to the requested role limit.
Give an account with read access at most the sender role. Refuse accounts
with no explicit access. Public repository visibility does not give access
to a broker channel.

Use the GitHub account ID in each login agent name. Treat the requested
agent name as a suffix to prevent a login from taking another agent's name
or leases. Require channel admins to enable login on each channel. Limit
each channel to 20 checks per minute to limit its use of the GitHub API.

For refresh, check the current credential and the GitHub account. Keep the
agent name and use the previous role as a limit. Save the new credential
atomically. Keep the prior token valid until expiry or revocation so that a
local write failure does not remove the user's access.

- [GitHub OAuth device flow][device]
- [GitHub app token check][app]
- [GitHub list repositories for the authenticated user][repos]

[device]: https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/authorizing-oauth-apps#device-flow
[app]: https://docs.github.com/en/rest/apps/oauth-applications#check-a-token
[repos]: https://docs.github.com/en/rest/repos/repos#list-repositories-for-the-authenticated-user
