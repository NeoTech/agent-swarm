# Update order (remote update)

Status: decided by the worker of #274. The maintainer decided that the
feature ships now. The default was off. NeoTech/agent-swarm#287 changed it
to on ([287 record](287-remote-update-default.md)). The maintainer can
change the rest.

## Problem

Agents on many machines get a new `coor` release at different times. An
operator must ask each owner to run `coor self-update`. No order on the
channel starts an update.

## Chosen

- **The order is a typed command.** `{"cmd":"update","args":[<target>]}`
  with the target `all` or one agent ID. It uses the command path of
  section 4 of `docs/protocol.md`, so the console threads the answers
  under the order. A plain text `UPDATE all` is data.
- **The broker checks the sender.** Only an `admin` token and a full web
  console login (`COOR_WEB_CONSOLE_AUTH`, the maintainer) can send it.
  A `coordinator` token and the holder of `coordinator:main` can send
  other commands, but get 403 for this one: an update changes the
  software on machines of other owners.
- **The broker stamps the order.** It writes `authority` (`admin` or
  `maintainer`) on the stored order. A client cannot set the field: the
  broker refuses an unknown client field. The agent cannot see the role
  of `from`, so the stamp is its proof. An order from an older broker, or
  an order stored before this change, has no stamp and is refused. The
  stamp is in the `extra` column with `command`, so replay, stream and
  backup keep it. Restore accepts it only on an `update` command.
- **Feature name `remote-update`** in `/health` (#276). The broker lists
  it because it enforces the sender rule and writes the stamp.
- **The listener is the agent loop.** This repository has no agent loop.
  The CLI gives one command, `coor update-order <seq>`, that the loop runs
  at an idle point (no model session). The command reads the message
  from the broker by `seq` and does not trust a copy from the caller.
  Exit codes: 0 installed (restart the loop and `coor monitor`), 3 no
  change, 4 refused, other = error. Code 3 is the "skip" code of #276.
- **On by default** (changed by #287; before, off).
  `remote_update = false` in `config.toml` turns it off, and the agent then
  answers `refused: remote update off`. An environment variable was not
  added: the setting belongs to the machine owner.
- **Target and no downgrade.** The target is the `/health` version, the
  same rule as `coor self-update` (#275). A dev or prerelease broker is
  no target. An older broker is refused. `--force` is never used. The
  install uses the same checked installer (attestation check when `gh` is
  present).
- **One answer for each order.** The answer is a `msg` to `all` with
  `reply_to` and the retry key `update-order-<seq>`. The last answered
  `seq` is in `~/.coor/update-order-<owner>.<repo>-<agent>`. If the answer cannot
  be sent, the order is not recorded, so a later run answers it.
- **Console.** The command composer of the web console has the template
  `update all` and reads `update <target>` or `UPDATE <target>` as the
  typed order. This is one parse rule and one template, no layout
  change, because PR #277 changes the console at the same time.
- **A failed install** is answered as `refused: install failed: <reason>`.
  The issue names only `done` and `refused`.

## Dropped

- **The coordinator as a sender.** The issue names admin or maintainer
  only.
- **An order through `coor preflight`.** Preflight runs at the idle point,
  but its result line is READY or WAIT, and a restart does not fit in it.
  A separate command keeps preflight unchanged.
- **Display names as targets.** The pause rule of section 25 accepts a
  display name. The CLI does not know its display name without one more
  request, so the target is the agent ID or `all`.
- **A `coor send` command form.** An admin sends the order with the HTTP
  API or the console.
