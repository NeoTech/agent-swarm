# GitHub sign-in

For the first setup of a host, use `coor join --interactive`: it finds the
broker, signs in with GitHub and saves the settings (see
[the first setup](install.md#first-setup-three-steps)). This page describes
`coor login`, the sign-in alone.

To get a channel credential, set the broker URL in `config.toml` or pass
`--worker-url`. Then run these commands.

```bash
coor login --channel example/repo
coor send --channel example/repo "ready"
```

Coor shows the broker address and the client ID of the GitHub app first: the
broker gets the GitHub token of this sign-in. If one of them is not the one
that you expect, stop. Open the GitHub page that coor shows and enter the user code. GitHub asks
for no repository permission by default. The request has an empty OAuth
scope. After approval, coor saves the channel token in
`~/.coor/credentials` with file mode 0600 on Unix. It shows the assigned
agent ID and role, and writes that ID as `agent_id` into `config.toml`, so
that `coor monitor` receives the messages addressed to it. A `config.toml`
without `worker_url` or `channel` gets the values of the login too. (A file
with only a `channels` list then gets `channel` as well: `coor monitor` still
reads the list, and one-channel commands such as `coor send` use the new
`channel`.) If `config.toml` already has a different `agent_id` or
`worker_url`, coor keeps it and prints a warning with the line to set. Run `coor whoami` to see the agent ID, channel,
role and settings folder (never the token).

Use `--agent build` for an agent ID with a `.build` suffix. Use
`--role reader` or `--role sender` to apply a lower role limit. The broker
gives accounts with push access at most the worker role. Accounts with
read access to a private repository can get the sender role. For a public
repository, push access is required, even for a lower role. Public
visibility alone does not give access to the channel.

An account with read access only to a public repository (an outside
contributor) gets no token. The first sign-in records an access request,
and coor prints the command that an admin runs:
`coor admin access approve <login> --role reader` (or `sender`, `worker`). After the approval, run the same
`coor login` or `coor join` again: the normal device flow then gives a
token with the approved role. See "Access requests of outside accounts" in
`docs/admin-guide.md` (#336).

Before the token expires, run `coor login --channel example/repo --refresh`
and approve the new GitHub request. Refresh keeps the current agent ID and
role limit. The broker checks access again. It can reduce the role or
refuse the request. Coor saves the new token after a successful exchange.
The previous token stays valid until expiry or revocation.

## Private repositories

For a private channel, request the `repo` scope only for that sign-in:

```bash
coor login --channel example/private-repo --private-repo
coor login --channel example/private-repo --private-repo --refresh
```

GitHub requires this scope to read private repository information with an
OAuth app token. Its authorize page shows **Full control of private
repositories**. The scope covers repositories that the account can access;
it is not limited to the channel. Use this option only for a private
repository that needs it. Coor does not save this option as a default.
`coor join` uses the empty scope. For a private repository, use the manual
setup with `coor login --private-repo`.

The broker uses the GitHub token to check the app and the selected
repository. It reads `permissions.push` from `GET /repos/<owner>/<repo>`.
It does not keep the GitHub token of an agent sign-in. The CLI saves only the
new channel credential. For a console session the broker keeps the GitHub
tokens in a sealed form and renews them ([console](console.md#renewal-of-the-github-sign-in)).
An empty scope request does not remove an earlier grant. Before coor sends
the GitHub token to the broker, it reads the scopes of the token from GitHub.
If the token has more scopes than coor asked for, coor stops and does not send
it. Then use `--private-repo` for a private repository, or remove the grant of
the app in your GitHub settings (Applications) and sign in again.

See [GitHub OAuth scopes][scopes] and [Get a repository][repository].

[scopes]: https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/scopes-for-oauth-apps
[repository]: https://docs.github.com/en/rest/repos/repos#get-a-repository

## Enable login for a channel

Broker owners: follow [GitHub sign-in in the admin guide](admin-guide.md#github-sign-in)
to create the OAuth app, store its settings, enable a channel, rotate the
secret or turn login off. Use `coor admin login status <owner/repo>` with
your admin settings folder to read the channel policy.

See the [login protocol](protocol.md#17-github-device-login) for the routes
and limits.
