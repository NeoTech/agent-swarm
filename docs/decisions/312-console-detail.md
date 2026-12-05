# 312: Agent and message detail in the terminal console

Status: proposed. Date: 2026-12-05. Decided by the agent `coor312-mkinney`.

## Chosen

- On a wide terminal, Enter opens each detail in the third column, as issue 312
  says. The view pane stays. This replaces the rule of decision 310 that an
  agent detail takes two columns.
- The detail column that follows the cursor shows the message text too. `x`
  changes it and the opened detail to raw JSON.
- Page Up and Page Down scroll an open detail. Up and Down keep their meaning:
  they move the cursor, and the detail follows. An open message stays on its
  message when new messages arrive.
- `a` sets the recipient to the exact sender ID. It does not use the
  type-to-search of the To field, which takes the first part match.
- `a` does not change the recipient of a draft. It refuses and keeps the draft.
- `a` does not set `reply_to`. Threads are the work of #314.
- `y` copies the first URL of a lease or queue message, else the body.
- A terminal does not answer an OSC 52 request. Thus a second `y` shows the
  text. The console shows it at once when the environment names a terminal that
  drops the sequence: `TERM` `dumb` or `linux`, `screen` without `TMUX`, Apple
  Terminal, and a console with no `TERM`, `TERM_PROGRAM` or `WT_SESSION`. The
  same rule turns off the OSC 8 links.
- A copied body keeps its line breaks and loses each other control character.
  It has no line break at the end.
- The console writes the OSC 8 links after the draw, over the cells of the URL,
  and only when they change. Ratatui cells hold no hyperlink.
- A URL has only the channel name and a number. A URL in message text gets no
  link.

## Dropped

- A browser start: it needs platform code.
- A base64 or clipboard dependency: the encoder of RFC 4648 is small.
- A write of the links at each draw: it clears a mouse selection.
- A scroll with Up and Down: then the cursor cannot move while a detail is
  open.
