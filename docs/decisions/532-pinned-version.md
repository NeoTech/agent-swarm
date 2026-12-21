# 532: a version pin for one agent

Status: taken by an agent for issue #532. Not an owner decision.

## Chosen

1. **`pinned_version = "<X.Y.Z>"` at the top of `config.toml`.** Each agent
   has its own settings folder, so each agent has its own pin. The form with
   `v` is accepted too.
2. **The pin is a maximum.** The target is the lower of the broker version
   and the pin. A pin never causes a downgrade.
3. **An order at the pin is done with no change.** At the pin, the answer
   is `ACK UPDATE done: v<pin> (pinned; the broker runs v<version>)` with
   exit 3. Thus a retry of an order that installed the pin, whose first
   answer was not stored, gives the same answer. Below the pin, the agent
   updates to the pin (exit 0), and the answer names the pin and the broker
   version. Above the pin, the order is refused and names the version of
   this executable, also when the broker runs the same release: a pin never
   causes a downgrade.
4. **`coor self-update --to` above the pin needs `--force`.** The plain
   command stops at the pin with a note, also with `--force`.
5. **A bad pin stops the update.** This is a value that is not a release, a
   key below a `[table]` line, or a file that coor cannot read (a
   `config.toml` that is a broken link too, not a missing file). A pin that
   is ignored in silence is worse than no update. To go on with a bad file,
   the user must fix it.
6. **The consoles get the pin from the stream.** `coor monitor`, `coor wrap`
   and `coor agent run` send the header `X-Coor-Pinned-Version`. An older
   broker ignores an unknown header. The value is display only. The mark
   shows only when the pin is older than the update target: only then does
   it hold the agent back.
7. **`coor status` names the pin** after `set` and `clear`. It has no form
   that only shows the status.

## Dropped

- The sha256 of the asset: the issue says that it is optional. The installer
  already checks the asset against the checksums of the release, and against
  its attestation when `gh` is present.
- An environment variable for the pin: it can differ between the loop and a
  shell of the same agent.

## Limit

The pin is in the settings folder, but the release is in the executable.
Agents that share one executable share one release: an update of one agent
replaces the release of the others, also above their pins. coor cannot find
the other agents of an executable, so it does not refuse this. It shows it:
`coor status`, `coor self-update` and the refused UPDATE answer of an agent
above its pin say that the executable runs a release above the pin. Give
each pinned agent its own executable.

An older `coor` refuses a `config.toml` with a key that it does not know. Set
the pin after the agent runs a release with this change.
