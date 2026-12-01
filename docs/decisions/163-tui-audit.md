# 163: Audit view in the TUI console

- **Status**: proposed (taken alone by the issue worker; the maintainer reviews later)

## Chosen

1. **A fifth view in the `v` cycle.** The Audit view is panel 4, after
   connections. It is in its own module, `cli/src/console/audit.rs`, because
   `model.rs` and `view.rs` are near the 400-line limit.
2. **Filters by key, sent to the broker.** In the Audit view, `f` selects
   the operation (all, then each operation of `coor admin audit`) and `t`
   selects the age (all, `1h`, `24h`, `7d`). The agent filter is the existing
   Space filter of the console. `/` searches the loaded lines on the client.
   The `f` key keeps its message-kind meaning in the other views.
3. **Requests.** The view loads when it opens, when a filter changes, on
   `u`, and every 30 seconds while it is open (the poll cadence of the feed).
   At most one request is in flight, and requests have at least 1 second
   between them. Thus fast filter keys give one request with the last filter.
   No audit request goes out while a different view is open.
4. **Refusal.** HTTP 401, 403 or 404 on the audit route shows `Audit not
   available for this login.` and stops the audit requests. It does not end
   the console: the feed request alone decides if the session ended.
5. **No token.** Each field goes through `one_line` and `Token::scrub` with
   the console token in the worker thread, as `coor admin audit` does.

## Why

Issue #163 asks for the view with the filters of `coor admin audit`, with no
extra cost for the broker and no token on the screen.

## Dropped

- **A text field for each filter** (a free `since` time or agent id). The
  cycle keys need no new input mode, and the agent comes from the fleet.
- **Saved audit filters in `console.toml`.** The saved-filter format would
  change, and the audit filters are short-lived.
- **A check of the role before the request.** The console session can read
  the route. The answer of the broker is the one source of truth.
