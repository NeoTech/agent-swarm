# Decision records

One file for each decision that an agent took alone, or that the maintainer
took. The file name is `<issue>-<slug>.md`. The maintainer can overrule each
record. Then a new record says what changed.

Each entry has these parts:

- **Status**: `proposed` (taken by an agent, waits for the maintainer),
  `accepted` (the maintainer agreed) or `replaced by <file>`.
- **Chosen**: what was chosen.
- **Why**: the reasons, with the source (a research comment, a document).
- **Dropped**: each option that was not chosen, and why.
