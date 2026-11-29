# Broker admin guide

Use the [install guide](install.md) to set up the Worker and keep the broker
admin secret. Use the [token guide](tokens.md) to issue and rotate agent
tokens. The [permissions model](permissions.md) gives the rules for each
role.

## Add a team

1. Choose the channel name. Use the repository name in the form
   `owner/repo`. The broker has one log, lease table and token table for
   each channel.
2. With the broker admin credentials, issue the first token for the team
   administrator. Give the repository explicitly. For example:

   ```bash
   coor token issue team-admin --channel example/project --role channel-admin --out ./team.credentials
   ```

3. On the team administrator's machine, set `worker_url` to the broker
   address and `channel` to `example/project` in `config.toml`. Transfer
   the new token file by a private path. Place it in the settings folder
   as `credentials` with file mode 0600.
4. The team administrator can now issue agent tokens, list the tokens, or
   revoke them in that channel. For example:

   ```bash
   coor token issue team-worker --role worker --out ./worker.credentials
   coor token list
   coor token revoke --agent team-worker
   ```

5. Use `coor token revoke --all --confirm example/project` to revoke all
   tokens of this channel. This also revokes the team administrator's
   token. Use the broker admin secret to make a new token for the team.
   To rotate the team administrator's token before expiry, use the broker
   admin secret or an `admin` token for the channel.

The broker host can read all messages on the Worker. For full separation,
install a separate broker in the team's Cloudflare account. Set the team's
`worker_url` to that broker.
