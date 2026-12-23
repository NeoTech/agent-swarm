# 577: a link change on the older lease of a stored conflict

## Chosen

A take by the holder that changes the `pr` link of its lease is checked in
two parts:

- A conflict that the lease has already, with its stored link, is a stored
  pair of a broker before #556. The renewal rule of #560 applies: only an
  older lease refuses the take (`taken_at`, then the key).
- A conflict that only the new link makes is refused, as for a first take.
  The lease of the other agent can be newer: the link is new, so the other
  lease was first for that pull request.

`coor bridge github` reads the `pr` of the broker answer. The line of a take
gives the link that the broker kept. When the broker left out the link, the
line says so.

## Why

The old code used the renewal rule only when the link did not change. A link
change then saw every conflict, also a newer lease of a stored pair. The
newer lease could then live on while the older one ended. That reversed the
winner of section 8.

## Dropped

- The renewal rule for each conflict of the new link. A take could then link
  a pull request that a newer `file:pr/<N>` already drives, and make a new
  conflicting pair. The broker must refuse that.
- A broker clock for the time of each link. The table has no such column,
  and the two-part check needs none.
