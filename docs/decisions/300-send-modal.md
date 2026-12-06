# The send box of the console is a modal (NeoTech/agent-swarm#300)

The request and the design are in NeoTech/agent-swarm#300 and
NeoTech/agent-swarm#302. These points were not in them. `coor300-mkinney`
took each one alone.

## `m` and `b` put the cursor in the text

Chosen: the box opens in the body, because the recipient is filled in. A
message then takes `m`, the text and Enter. With no recipient, the box opens in
the To field.

Dropped: open in the To field first, as the old send box did. It adds one key
to each message.

## A draft keeps its recipient

Chosen: `m` or `b` with an unsent draft opens that draft with its recipient, as
before. The To line is the first line of the box.

Dropped: give the draft to the selected agent or to `all`. The text was written
for one reader, and a change that the operator did not ask for can send it to
a different one.

## The search is apart from the recipient

Chosen: the To field shows `<search>_  ->  <recipient>`. The recipient is what
a send uses at each moment. A new snapshot does not change it. With no match,
the typed text is the address, so that `group:<name>` stays possible.

Dropped: accept only a listed recipient, as the web console does. The TUI
accepts a typed address today. An erased search that restores the old recipient
is also dropped: the field would hold a recipient that it did not show.

## The result stays for 2 seconds

Chosen: after a stored message, the box shows the result and closes after 2
seconds. Enter or Esc closes it at once. Other keys do nothing in this time.
The status line keeps the result for 30 seconds, as before.

Dropped: wait for a key. A message would then take one more key.

## The reason of a failed send names no key

Chosen: the reason says `A new send retries the same message and key.` The old
text said `Enter retries`, and in the To field Enter does not send. The key
line of the box comes from the key table.
