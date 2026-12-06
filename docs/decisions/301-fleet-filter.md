# Fleet filter and view search of the console (#301)

## How the old search behaved

`/` opened one text for the whole screen. An item matched when the text was
one part of its JSON form. It failed in these ways. Each case has a test in
`cli/src/console/fleet_filter_tests.rs`.

- A field name matched. `streams` or `agent_id` matched each agent.
- Two words had to be next to each other in that order.
- The shown status words (for example `usage limit`) did not match.
- An expired lease matched.
- A review slot of the queue and the `pr:N` form of a lease did not match.
- No match mark and no count of the fleet.
- The selection was a position. A shorter list moved it to another agent.
- A search for a message also removed agents from the fleet.

## Chosen

- `/` acts on the focused pane (the key map of #302): a fleet filter and a
  view search, two texts. Dropped: one text for both, because a search for a
  message then hides the fleet.
- The same word rule for both: each word, any part, any case, values only.
  Dropped: fuzzy match (letters in order). It matches too much in 50 agents.
- The filter reads named fields only. Dropped: all values of the agent
  record, because times and counters then match digits.
- The `idle` of the Doing line does not match; `idle` means the live state.
  The `d` key still shows the agents with no work.
- `console.toml` keeps the filter, as it keeps the search.
- The owner is not a normal fleet line. It shows only when a word matches it,
  so that the fleet entries do not grow. Dropped: an owner line on each entry
  (the layout is #310).
- The mark is reverse video, so it stays with `NO_COLOR`.
