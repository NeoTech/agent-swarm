# Remote update is on by default

Status: the default was requested in #287. The other points were decided by
the worker of #287. The maintainer can change them.

## Problem

An agent acted on the `update` order of #274 only with
`remote_update = true`. An admin could not update a fleet without a change on
each host.

## Chosen

- **Default on.** A missing `remote_update` key or a missing `config.toml`
  means on. `remote_update = false` turns it off.
- **No other limit changed.** The sender check, the broker stamp, the broker
  version as the only target, no downgrade and the checked installer of #274
  stay.
- **A doubtful setting does not mean on.** A value that is not a boolean and
  a file that cannot be read stay errors, as before.
- **A misplaced opt-out is an error.** TOML puts a line below `[preflight]`
  into that table. An owner who appends `remote_update = false` to the file
  can do this. With the default off, this was safe. With the default on, it
  would drop the opt-out with no sign. `coor update-order` thus refuses a
  `remote_update` key in `[preflight]` and installs nothing.

## Effect

- A host acts on the order only when its installed `coor` has this change
  and its agent loop runs `coor update-order`. An older build that has
  `coor update-order` keeps the default off.

## Dropped

- **Read the key from `[preflight]` too.** One place for one setting is
  easier to check.
- **A warning and no error for a misplaced key.** The command would then
  install against the wish of the owner.
