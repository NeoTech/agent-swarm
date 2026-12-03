# 273. The "No owner" chip

Issue #273 asks for the chip, its order and its rule for retired agents.
These choices were taken alone.

## 273.1 The chip has its own selection value

Chosen: `selectedOwner` is `null` for "No owner" and `''` for all owners.

Why: an owner name is text. A text marker can be the same as a real owner
name. `null` cannot.

Dropped: a reserved text value, for example `No owner`.

## 273.2 The same list rule as the named owner chips

Chosen: the chip counts each listed agent. Retired and gone agents count
only while they are shown. A selected chip stays. Service agents count, as
they do for the named owner chips.

Why: one rule for all owner chips (#162, #238).

Dropped: a rule that also follows the Services box and the role filter.

## 273.3 The Owner column does not change

Chosen: the Owner column and the profile card still show `Unknown` for an
agent without an owner.

Why: the issue asks for the chip only.

Dropped: the text `No owner` in the column and the card.
