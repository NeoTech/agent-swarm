# 32: Linters, formatters and repository checks

- **Status**: proposed

## Chosen

- `scripts/lint.sh` runs all checks from the repository root:
  - `cargo fmt --check` with `rustfmt.toml` (default style).
  - `cargo clippy -p coor --all-targets -- -D warnings`, with the lints
    `unwrap_used`, `expect_used` and `panic` set to `deny` in
    `[workspace.lints.clippy]`.
  - `cargo deny check` with `deny.toml`: advisories, licences, bans and
    sources.
  - Prettier `--check` on `worker/src`.
  - ESLint with typescript-eslint on `worker/src`.
  - markdownlint (markdownlint-cli2) on `README.md` and `docs/`.
  - Two repository checks: a source file over 400 lines, and a source file
    without a comment in its first 3 lines (the provenance comment).
- The two format checks are warnings until the one-time reformat PR
  (branch `issue/32-cargo-fmt`) merges. Then `FORMAT_STRICT=1` in
  `scripts/lint.sh` makes them failures. All other checks are failures now.
- Tests can use `unwrap`, `expect` and `panic`. `clippy.toml` sets
  `allow-unwrap-in-tests`, `allow-expect-in-tests` and `allow-panic-in-tests`.
  These settings do not cover the helper functions of the integration test
  crates in `cli/tests/`. Thus each crate root in `cli/tests/` has one
  `#![allow(...)]` line for the three lints.
- Prettier, not Biome, formats the Worker. Prettier 3.10.1 has no runtime
  dependencies. ESLint with typescript-eslint must run for the type-checked
  rules (`no-floating-promises` needs type information). Biome would be a
  second linter next to ESLint, with its own rule set and a native binary for
  each platform. `printWidth` is 120 because the current code uses about 120
  characters. The default of 80 changes 11 of 11 files. 120 changes 7 files.
- ESLint uses `recommended-type-checked` with `no-explicit-any`,
  `no-floating-promises` and `no-misused-promises` as errors. The test files
  (`worker/test/*.mjs`) are plain JavaScript and are not linted.
- markdownlint uses the default rules without MD013 (line length). The
  documents use long lines in tables and lists.
- The licence allow-list of `deny.toml` holds permissive licences that are
  compatible with Apache-2.0 only: Apache-2.0 (also with LLVM-exception),
  MIT, ISC, BSD-2-Clause, BSD-3-Clause, Zlib, Unicode-3.0,
  CDLA-Permissive-2.0 and Unlicense. A crate with more than one version is a
  warning, not a failure.
- The Node tools are dev dependencies of `worker/` at exact versions. The
  repository has no root `package.json`, and one lock file is easier to keep
  current. Each version was published at least one week before this record.

## Why

- Issue #32: different agents format code in different ways. The AGENTS.md
  rules (no `unwrap`, no `any`, no unhandled promise, 400-line files,
  provenance comments) had no automatic check.
- The one-time reformat touches most Rust files. A separate PR, merged when
  no other Rust or Worker PR is open, causes no merge conflicts.

## Dropped

- Biome: see above.
- A root `package.json` for markdownlint: a second lock file and a second
  `npm ci` for one tool.
- `allow-*-in-tests` only, without the `#![allow]` lines: Clippy flags the
  helpers in `cli/tests/common/`, because they are not `#[test]` functions
  and are not in a `#[cfg(test)]` module.
- A check of the provenance text itself (for example a required source
  name): the wording is free. The check finds only a missing comment.
