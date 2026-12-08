# 385: preflight pace line

Status: taken by an agent for issue #385. Not an owner decision.

## Chosen

1. **Which limits are weekly.** A reading is weekly when its label
   contains `week` (any case) and its reset is 0 to 168 hours in the
   future. This matches `Current week (all models)` and the model week
   lines of claude, and `Weekly Limit Remaining` of agy. No new key names the
   weekly limits.
2. **Where the reason goes for `READY review-only`.** The result line
   `READY review-only` has no reason field (section 25). The pace reason
   goes into the stderr line of the usage check (`Check.detail`). With
   `pace_action = "wait"` the reason is the WAIT reason: `pace: <tool>
   <label> <n>% used, <m>% of the week gone (margin <k>)`.
3. **Order.** The hard limits (`wait_percent`, `review_percent`) come
   first. A usage WAIT wins over a pace result, so its retry stays the time
   to the reset.
4. **Strict compare.** `used > line + margin` triggers; `used` on
   `line + margin` does not, as the issue says.
5. **Two limits over their lines.** The limit furthest over its line
   (`used - line`) is named and gives the retry.
6. **Retry.** The second of the week at which the line reaches
   `used - margin`, minus the seconds already gone, rounded up, clamped to
   1 to 86400 s (the broker limit). The agent asks again later if the line
   is still short.
7. **Config check.** `pace_margin` must be a number from 0 to 100.
   `pace_action` without `pace_margin` is a preflight error: a profile that
   seems to turn on a check but does not is refused, as the other profile
   checks do.
8. **Module.** The pace code is in `cli/src/preflight_pace.rs`, because
   `preflight_usage.rs` was at the 400-line limit. `judge` calls
   `pace_check` after the hard limits.

## Dropped

- A `pace_limits` key that lists the weekly labels: more config for no
  known need. It can come later without a break.
- Pace on the 5-hour session limit: out of scope in the issue.
- A pace reason in the `READY` result line: it would change the result
  format that agents and the broker parse.
