# Person messages: one place, the recipient, and Seen for all

Issue: #627. Status: taken alone, the maintainer reviews later.

## Choice

- **One place for each message.** While the Person messages list is open, the
  page draws no toast for a person message. A message that the open list
  showed gets no toast after the list closes. The bell still counts it: an
  open list does not prove that a person read each card (decision #131).
- **Seen removes the toast everywhere.** An ack of the same person from a
  different browser also removes the toast. The bell count stays the local
  read state, because the terminal console uses the same count rule.
- **The recipient is on the card.** `to everyone` for a message to `all`, and
  `to you` for a message to the viewer. The list has no other recipients.
- **`Seen, all` is `Seen ✓` for each unread message.** It sends one ack for
  each, the oldest first, one at a time. Each ack keeps its nonce, so a retry
  stores no second ack. It stops at the first refusal, keeps the messages
  before it as seen, and says how many are done.
- **A login that cannot send** gets the button too. It clears the bell in that
  browser and sends nothing.

Alerts of stalled agents keep their toast. They are not in the list.

## Reason

The word "Seen" already means a confirmation to the sender. A button with the
same word that sends none would tell the person something that is not true.

## Options dropped

- `Seen, all` that only clears the bell for each login. The senders would then
  see `not seen yet` for a message that the person marked as seen.
- One ack for many messages. It needs a new message form in the protocol.
- All acks at the same time. The send rate can refuse some of them, and the
  page could not say which message is the next one.
- Toasts that come back when the list closes. The person saw these messages.

## Validation

`worker/test/web_console_inbox.test.mjs` has a page script test for each
point: the open list, a seen message, the recipient, `Seen, all`, a refusal in
the middle, and a login that cannot send.
