# 423: File-length settings and a docs recipe for worker briefs

- **Status**: proposed

## Chosen

- The file-length check of `scripts/lint.sh` moves to its own script,
  `scripts/file-length.sh`, with three settings in the environment:
  - `LINT_MAX_LINES` (default `400`): a source file with more lines fails.
    `0` turns the check off.
  - `LINT_MAX_GROWTH` (default `0`, off): a source file that grew by more
    lines than this against the base fails. A new file grows from 0 lines.
    A file that git sees as a rename (`git mv`) keeps the line count of its
    old path. A split into a new file still counts as growth of the new
    file: set a limit that is larger than the new files of a normal split.
  - `LINT_BASE` (default: the merge base of `HEAD` and `origin/main`): the
    revision to compare with.
- A bad value (not a whole number, more than 9 digits) and a growth limit
  with no base are errors with exit code 2. They do not pass in silence.
- The growth limit is off by default, also in CI. The 400-line rule of
  `AGENTS.md` stays the gate. A contributor who wants the growth check sets
  `LINT_MAX_GROWTH` in the local shell, as the local check of the suggestion
  does.
- `scripts/file-length.test.mjs` runs the script in throwaway git
  repositories. `scripts/lint.sh` runs it with the other `node --test`
  checks.
- `docs/briefing-workers.md` is the recipe for a worker brief: role, scope,
  the lease to take, the `ACK` lines and where to report, with one worked
  example. It uses only commands that `docs/agent-reference.md` documents.

## Why

- Issue #423: the limit was a constant in `scripts/lint.sh`. A change of the
  limit needed an edit of the script. The issue asks for a setting, and for a
  growth limit for each PR as an option.
- An environment variable needs no new file format and no new dependency.
  `FORMAT_STRICT` and the other settings of the script are also plain shell.
- A growth limit on by default would fail most feature PRs that add a test
  file of normal size. The value depends on the team, so the user chooses it.
- A separate script can be tested alone. `scripts/lint.sh` needs the
  Worker modules, cargo-deny and cargo-audit before it reaches this check.

## Dropped

- A settings file (for example `.lint.toml`): one more format to parse in
  shell for two numbers.
- A growth limit in CI now: it is a decision of the team. Set
  `LINT_MAX_GROWTH` in the `scripts/lint.sh` step of
  `.github/workflows/ci.yml` to turn it on.
- A split that does not count as growth: git cannot tell a split from new
  code. A growth limit that also checks the total of all files would need a
  second setting, and the issue asks for one limit.
- A growth check of each commit: a PR is the unit of review, so the base is
  the merge base with `main`.
