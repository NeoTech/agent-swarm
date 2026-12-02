# 227: Recent messages shows the newest thread first

Status: accepted

## Chosen

The web console draws Recent messages with the newest thread first. A thread
ranks by the highest `seq` of its messages. Inside a thread the order does not
change: the first message, then the replies in sequence order.

## Why

With 1000 messages the newest message was at the bottom. A person had to
scroll or search. A new reply moves its thread to the top, so a person sees
new activity first. The fleet inbox already lists the newest first.

## Dropped

- Open the list scrolled to the bottom. The scroll anchor logic redraws the
  list on each snapshot. A fixed order is simpler and needs no scroll state.
- Reverse the whole list, replies included. This would put a reply above its
  message.
- A broker change. The broker log and the wire format stay the same. Only the
  console draw order changes, so old stored messages and old clients work.
