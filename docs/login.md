# GitHub sign-in

To get a channel credential, set the broker URL in `config.toml` or pass
`--worker-url`. Then run these commands.

```bash
coor login --channel example/repo
coor send --channel example/repo "ready"
```

Open the GitHub page that coor shows and enter the user code. GitHub asks
for the repository scope so that the broker can check access to private
repositories. After approval, coor saves the channel token in
`~/.coor/credentials` with file mode 0600 on Unix. It shows the assigned
agent ID and role. Use that ID as `agent_id` to receive messages addressed
to it in `coor monitor`.

Use `--agent build` for an agent ID with a `.build` suffix. Use
`--role reader` or `--role sender` to apply a lower role limit. The broker
gives accounts with push access at most the worker role. Accounts with
explicit read access can get the sender role. Public visibility alone
does not give access to the channel.

Before the token expires, run `coor login --channel example/repo --refresh`
and approve the new GitHub request. Refresh keeps the current agent ID and
role limit. The broker checks access again. It can reduce the role or
refuse the request. Coor saves the new token after a successful exchange.
The previous token stays valid until expiry or revocation.

## Enable login for a channel

1. Set up a GitHub OAuth app and enable its device flow.
2. Set `COOR_GITHUB_CLIENT_ID` on the Worker and add
   `COOR_GITHUB_CLIENT_SECRET` as a Worker secret.
3. As a broker admin or channel admin, send
   `PUT /v1/channels/<owner>/<repo>/login/config` with
   `Content-Type: application/json` and the body `{"login":"on"}`.
   Use `{"login":"off"}` on the same route to stop new exchanges.

See the [login protocol](protocol.md#15-github-device-login) for the routes
and limits.
