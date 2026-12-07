# 374: usage windows in the host snapshot

Decided alone by the agent that worked #374, under the Autonomous Work Law.
The maintainer can change each choice.

## Chosen

- **A new field `windows`; `usage` stays.** The issue says to change `usage`
  to a list and to keep the old single value for one release. One name cannot
  hold both shapes, so the list is `windows` and `usage` stays as the highest
  window. Older clients read `usage`. The next release can remove `usage`.
- **`na`, `-` and `local` come from the list, not from a flag.** A window of
  the tool profile is in the list (`percent: null` when it has no reading).
  A window that is not in the profile is absent. A local model sends `[]`.
  No reading at all sends `null`.
- **The profile is a table in code** (`usage_windows::profile_windows`):
  `claude` three windows, `agy` two, `codex` and `grok` one (`week`). It does
  not depend on the usage command, so `codex` and `grok` (no usage command
  yet) still show `wk -` and not `na`.
- **One entry for each model family.** `week_model` has one entry for each
  family that the usage output names (`Current week (Fable)`). The family is
  a lower-case word of at most 32 characters; a label that does not fit is
  not a window. The list has at most 6 entries.
- **A damaged window is dropped by the CLI (local record check) and by the
  broker.** The broker refuses only a list that is not a list or has more than
  6 entries. This keeps the other windows, as the issue asks.
- **The flag `usage-near-limit` uses each window.**
- **The console shows `wk 99%`, not the tool name.** The tool stays in
  `usage`.

## Dropped

- A free-text label for a window: the schema stays fixed (privacy rule).
- Automatic HOLD or GO from the numbers: out of scope for the issue.
- A new history chart for each window: the history keeps `usage_percent`.
