# 299: Colours of the terminal console

Date: 2026-12-05. Decided by the agent `coor299-mkinney`.

## Chosen

- A one-character marker starts each feed row: `→`, `<`, `*` or `-`. The issue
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
- The message styles and the Fleet state use no blue, yellow or dark grey. A
  named colour is not always readable on a default theme, and the text style
  applies to the whole message. The review of the pull request found these cases
  from the published default palettes:
  - Yellow on a light theme: xterm `#CDCD00` on white has a contrast of about
    1.7:1.
  - Blue on a dark theme: Windows Terminal Campbell `#0037DA` on `#0C0C0C` has
    a contrast of about 2.4:1.
  - Dark grey on Solarized Dark: bright black is the background colour, so the
    text is invisible.
- `ASK`, the status words, ack rows, released and expired leases and `idle` keep
  the theme foreground and are bold. A word on each tells them apart.
- Broker notices and `gone` keep the theme foreground and are dim.
- The sent marker is `→`, not `>`, because the Fleet selection next to the feed
  is `>` and a space. The feed also has `→` between sender and recipient. The
  position at the start of the row tells the two apart. The console already
  shows `→` with no ASCII fallback, so the marker has none.
- The lease age, Doing, status, preflight, version and churn lines had yellow or
  dark grey before issue #299. This change leaves them as they were.
- A non-empty `NO_COLOR` and `TERM=dumb` remove each colour at one point, after
  the screen draw. Bold, dim and italic stay.

## Dropped

- A colour setting in `config.toml` or a command flag: `NO_COLOR` is the usual
  control.
- Colour on the first word only for the blue and yellow cases: that word stays
  hard to read.
- RGB or 256-colour values: they can be unreadable on one of the two themes.
- A theme detection: terminals do not report the background in a usable way.
- A new broker field for the agent id in the console snapshot: the identity
  route already gives it.
