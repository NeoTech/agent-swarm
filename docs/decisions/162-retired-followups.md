# Follow-ups to hiding retired agents

Status: proposed - waits for the maintainer.

## Chosen

- `coor console` toggles retired agents with `R` (Shift+r). `r` changes the
  role filter, so `R` is next to it. The choice lasts for the session only.
- The `R` key is not in the help text and not in the fleet title. Those
  lines are in the TUI snapshots, and #163 changes the same snapshots. A
  help line is a small follow-up after #163 merges.
- While retired agents are hidden, they are not in the Send `To` list of the
  web console and not in the address picker of `coor console`. An agent ID
  typed by hand still works: the broker decides delivery.
- The web console shows no owner chip for an owner whose agents are all
  retired, while Retired is off. A selected owner keeps its chip, so the
  operator can see and clear the owner filter.
- The broker test of the three `token_state` cases runs on in-memory SQLite
  with a test clock (`worker/test/console_table.test.mjs`). An expired token
  needs a clock past its expiry, and the HTTP routes permit one day at least.

## Dropped

- Save the `R` choice in `console.toml`: it changes the filter file format.
- Remove the selected owner when its chip goes away: the rows of the current
  render are already drawn, and the filter would change without a click.
- A Miniflare test that waits for a real token expiry: too slow.
