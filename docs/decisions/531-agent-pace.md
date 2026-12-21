# 531: pace settings for each agent

Status: taken by an agent for issue #531. Not an owner decision.

## Chosen

1. **Two flags, no profile file.** `--pace-margin <points>` and
   `--pace-action review-only|wait`, on `coor agent init` and on
   `coor agent new` in both modes. They have the names of the keys of #385.
2. **The place is `[preflight.usage.<tool>]` of the `config.toml` in the
   COOR_HOME of the agent.** `coor preflight` reads it already. There is no
   second place for the same value, and `agent.env` does not change.
3. **The flags that are given win; the other values stay.** A run without
   the flags changes nothing, as for `[wrap]` (#497).
4. **An action needs a margin.** `--pace-action` with no `pace_margin` in the
   flags or in the file is an error (exit 2) before a write. Preflight
   refuses such a profile (#385).
5. **The file is edited by line.** The comments and the other keys stay.
   Then coor reads the new text again: it must be the old settings plus the
   set keys, and the check of `coor preflight` must accept it. Else the file
   does not change and the error names the table.
6. **`--check`** reports a different value as drift and writes nothing.

## Dropped

- A profile file (`--usage-profile <file>`): the issue gives it as an
  alternative. The two flags are enough for its done-means.
- A flag value that turns the check off: delete the two keys. It can come
  later without a break.
- The pace check between wrapped sessions: that is #541. The values that
  `coor agent new --mode wrap` writes are ready for it.
