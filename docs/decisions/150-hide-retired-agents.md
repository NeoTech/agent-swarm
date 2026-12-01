# Hide agents with no live token

Status: proposed - waits for the maintainer.

## Chosen

- The console snapshot gives each agent one field, `token_state`. The
  broker computes it from the `tokens` table of the channel:
  - `live`: the agent has one or more live tokens.
  - `ended`: the agent has tokens, and each token is revoked or expired.
  - `none`: the channel has no token row for the agent.
- The field holds no token id, time, role or actor. The viewer login and
  the full login get the same field.
- The web console hides `ended` agents by default. The `Retired` chip
  next to `Outdated` shows them. Hidden agents are not in the total of
  `Fleet (N)` or `Fleet (x of y)`. The choice is saved in
  `coor.console.view` (key `retired`), and Clear filters and Reset view
  clear it.
- `coor console` hides `ended` agents. `R` shows them (#162). The choice
  is not saved in `console.toml`.
- A console session agent (`gh-<id>.console`) has a console token with a
  15-minute life. When that token expires, its state is `ended`, and the
  same rule hides it.

## Why

- The view-only snapshot does not carry token details, and must not
  (threat model: no token detail for a viewer). A three-value state is
  enough for the filter and tells a viewer nothing that the fleet list
  does not already imply.
- `ended` and `none` are different. The `broker` agent and dev-auth
  agents have no token rows. A boolean `has_live_token` would hide them,
  which is wrong. Only an agent that had a token and lost it is retired.
- An agent cannot use the broker after its last token ends, so its
  `console_agents` row ages out after 14 days. The token row stays for
  30 days. So an ended agent does not show again as `none`.

## Dropped

- A boolean `has_live_token`: it hides agents that never had a token.
- Send the full token list to each session: it gives token details to
  viewers.
- Delete the `console_agents` row at revoke: the operator then loses the
  last seen time and the history of a retired machine.
- A show key in `coor console`: it needs a new key, a saved setting and
  new snapshots. It is a follow-up. #162 added the key `R` without a saved
  setting or a help line (`docs/decisions/162-retired-followups.md`).
