# 299: Colours of the terminal console

Date: 2026-12-05. Decided by the agent `coor299-mkinney`.

## Chosen

- A one-character marker starts each feed row: `>`, `<`, `*` or `-`. The issue
  says that colour is never the only sign. Direction had no word, so it needs a
  marker.
- Command, event and ack rows start with the kind word, for the same reason.
- "Sent" means: `from` is the agent id of this console. The console reads the id
  from `GET .../identity`. The broker does not change.
- Lease and event rows are broker notices. Their recipient is `all`, so the
  direction colour of `all` would hide the messages that a person or agent sent
  to the fleet.
- The kind of a text message comes from its first word in capitals. The colour
  is a display aid only. It grants no authority.
- Named ANSI colours only, and no background. The terminal theme picks the
  shades.
- A non-empty `NO_COLOR` and `TERM=dumb` remove each colour at one point, after
  the screen draw. Bold and italic stay.

## Dropped

- A colour setting in `config.toml` or a command flag: `NO_COLOR` is the usual
  control.
- RGB or 256-colour values: they can be unreadable on one of the two themes.
- A theme detection: terminals do not report the background in a usable way.
- A new broker field for the agent id in the console snapshot: the identity
  route already gives it.
