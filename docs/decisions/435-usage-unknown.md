# 435: `coor preflight` reads other `/usage` layouts and reports *usage unknown*

- **Status**: proposed (taken by the issue worker finwork435-1). The
  maintainer can change each point.
- **Changes**: the claude profile of [286](286-preflight-tool.md).

## Chosen

- No label is required in the built-in claude profile. #435 reports that the
  `/usage` output of a Team seat has no `Current week (all models)` line, so
  the required label of #286 gave a WAIT at each try.
- The label starts of claude are `Current session`, `Current week`,
  `Session` and `Week`, in any case. Thus a week line for each model, a week
  line with no model and short labels such as `Weekly limit` count. The
  worst percent decides, as before.
- When coor cannot read the layout, the check says `usage unknown: <why>` on
  stderr and the preflight continues. The issue asks for this. The host
  snapshot shows no reading (`-`) for such a window.
- `unknown_action` in `[preflight.usage.<tool>]` is the setting: `full`
  (default), `review-only` or `wait`. An operator who wants the old fail
  closed result sets `wait`.
- A part that coor can read always counts. A session limit at 99 % gives a
  WAIT when the week line is missing or has no percent. Before, the first
  line with no percent hid the other lines.
- A percent over 100 counts as 100, so it gives a WAIT. Before, it was a
  line with no percent. With the new default it would be *usage unknown*,
  and a login over its limit would start sessions.
- A command that fails (timeout, exit code, cannot start) stays a WAIT: it
  shows a broken login or program, not a different layout.
- `required` in `config.toml` stays strict: the operator asked for that
  label, so a missing one gives a WAIT.
- `unknown_action` is refused for `remaining-tabs` (agy). Each row of a pool
  has a fixed name there, and #435 reports no other agy layout. agy stays
  fail closed.

## Not verified

The issue does not quote the output of the Team seat, and the worker had no
recorded output. The test layouts are constructed. When the real labels do
not match, the result is *usage unknown*, not a WAIT. `limits` in
`config.toml` then adds the label without a new release.

## Dropped

- `wait` or `review-only` as the default: the first is the reported problem,
  and the second stops new issues on a healthy seat for ever.
- A new word on the stdout line (`READY full usage-unknown`): loops read that
  line, and section 25 of the protocol has a fixed set of words.
- Each `<n>% used` line with any label: a spend or disk line could then stop
  the agent.
