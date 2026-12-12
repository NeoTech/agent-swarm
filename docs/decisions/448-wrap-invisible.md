# 448: coor wrap types each invisible character as a space

Status: taken alone by an agent (Autonomous Work Law). Issue #448, an
audit finding of #447.

## Choice

A new module `cli/src/wrap/invisible.rs` has one function, `is_invisible`.
`clean()` in `cli/src/wrap/classify.rs` uses it in place of the old short
list. The function is a fixed list of ranges from the Unicode Character
Database 16.0:

- each character of General Category Cf, the tag characters
  U+E0000-U+E007F and U+061C included;
- each variation selector and U+034F COMBINING GRAPHEME JOINER;
- the blank Hangul fillers (U+115F, U+1160, U+3164, U+FFA0) and the Khmer
  inherent vowels (U+17B4, U+17B5);
- General Category Co (private use) and each noncharacter;
- plane 14 in full and the planes 4 to 13, which have no assigned visible
  character in Unicode 16.0;
- U+FFF0-U+FFF8: not assigned, but with the property
  Default_Ignorable_Code_Point. A screen can show nothing for them.

Each such character becomes a space, as `docs/wrap.md` and item 7 of
`docs/decisions/446-coor-wrap.md` say.

## Why

- The tag characters are the known hidden form of a prompt injection. The
  operator must see each character that the tool gets.
- No new dependency. Rust `std` has no General Category test, and the
  list is short.

## Dropped

- A dependency that gives the General Category (for example a Unicode
  property crate), and an allow list of visible categories (L, M, N, P,
  S, Zs). Both need the full table. The issue does not need a new
  dependency for the known attack.
- The other characters of Category Cn (not assigned) in the planes 0 to 3
  stay. A test of each needs the full table. They are not default
  ignorable: a terminal usually shows a box or a question mark for them.
- The notes rule (`cli/src/notes.rs`, `worker/src/channel_notes.ts`) has a
  similar short list. It is not in the scope of this issue.
