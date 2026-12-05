# 321: Layouts that the user selects, hidden sections and zoom

Status: proposed. Date: 2026-12-05. Decided by the agent `coor321-mkinney`.

## Chosen

- The sections are Fleet, the view pane and the detail. The issue also names
  Messages, Leases, Traffic, Audit, the send box and the status. Since #309 and
  #310, the five views are tabs of one view pane (`1` to `5`), so the view pane
  is one section. Since #300, the send box is a modal, not a section. The status
  is the footer: it shows refusals, the fallback advice and the keys, so it
  always shows, as does the header.
- Keys: `L` for the next layout, `F`, `V` and `D` to hide or open a section, and
  `z` for the zoom. No current key has these letters. `F`, `V` and `D` are the
  first letters of the sections. Capital letters, as `R` and `S`, are less
  likely to be pressed by accident.
- The layouts: auto (the #310 width rule, the default), horizontal (the
  sections top to bottom at full width), vertical (Fleet and the view side by
  side) and columns (Fleet, the view and the detail side by side). The issue
  says "three or more columns". The console has three sections, so columns has
  three.
- Fit rule: a pane side by side with another needs 40 columns, and a pane in the
  horizontal stack needs 6 rows. Six rows show four lines, and a stack of three
  fits 80x24. A layout that does not fit draws the auto layout, with one line
  under the header. The choice stays.
- The footer shows `L <layout name>` at rank 23, after the cursor keys. A narrow
  footer cuts it with the other late keys. The zoom and hide keys are only in
  the help: the footer at 160 and 250 columns must keep the fleet filter keys.
- Fleet or the view pane always stays open. The focus lives in one of the two,
  and the detail follows the focus. A key that would hide the last one of the
  two says so on the status line and does nothing else.
- With the detail hidden, an opened detail is in place of the view pane, as in
  the normal layout. With the view pane hidden too, the agent detail is in
  place of Fleet. A view key (`1` to `5`, `v`) opens a hidden view pane, so that
  the key changes the screen.
- The zoom draws only the focused pane, as the narrow layout does, but with no
  tab line and with the normal fleet entry. `Tab` moves the focus and the zoom
  follows it.
- The layout and the hidden sections are saved in `console.toml` with the
  filters. The zoom is not saved: it is a short view. A saved file with an
  unknown layout or with Fleet and the view both hidden is refused, as the other
  invalid filters are.

## Dropped

- A section for each view (Messages, Leases and the others): the focus, the
  cursor and the detail of #309 and #312 work on one view pane. Several view
  panes need a second cursor.
- Four or more columns: there are only three sections.
- A hidden footer or header: the fallback line, a refusal and the keys would be
  lost.
- `L layout <name>` in the footer: it pushed the `d doing` and `R retired` keys
  out at 160 and 250 columns.
- A fallback to the nearest named layout: the auto layout already fits each size
  from 60x16.
