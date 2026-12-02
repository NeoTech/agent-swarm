# 251: One check for each repository option of the CLI

Status: taken by the agent (Autonomous Work Law). The maintainer can change
it.

## Problem

`coor queue merge audit --repo` used its own `is_repo` check. That check
accepted a repository name of the token form, so the value went into the
`gh` arguments and the report. `coor bridge github` had a wrapper of
`Channel::parse`. The `--channel` option, `coor login --channel` and
`coor token revoke --all --confirm` kept the text unchecked until a later
step. This is the same class as #237, #244 and #247.

## Decision

- `Channel::option` is the one check for a command line value of the form
  `<owner/repo>`. It calls `Channel::parse` and gives a usage error (exit
  code 2) that names the option and does not repeat the value.
- Each parser calls it when it reads the option: `args::settings_option`
  (`--channel` of each command), `coor monitor --channel`,
  `coor login --channel`, `coor token ... --confirm`, and `--repo` of
  `coor bridge github` and `coor queue merge audit`. The positional
  repository of `coor join` and `coor admin login` already used
  `Channel::parse`.
- `--repo` is stored as a `Channel`, so no unchecked text reaches the `gh`
  arguments. The hand-rolled `is_repo` helpers are deleted.
- `repo_option_tests::every_repo_option_is_refused_through_channel_parse_before_any_call`
  walks each subcommand with a repository value. It gives token-shaped
  values and checks a usage error, no echo of the value and no read of the
  environment before the refusal (so no setting, credential, request or
  `gh` call). A second test finds each source file with `<owner/repo>` in
  its usage text or a call of `settings_option`, and fails when the walk
  does not name it.
- `coor queue merge audit --repo` now has the channel rule. The old check
  also took an owner with `_` or `.`, an owner of 40 to 100 characters, an
  owner that starts with `-`, and the repository `.` or `..`. GitHub user and
  organization names do not have these forms, and the default of `--repo`
  (the channel name) already had the channel rule. One known loss: a GitHub
  Enterprise managed user login has `_`, so the audit cannot name the
  personal repository of that user.
- A bad `--channel` flag is now a usage error (exit 2) at parse time, not a
  configuration error from `settings::load`. A channel from the settings
  file or `COOR_CHANNEL` keeps the old check and error, so stored data and
  old settings files do not change.

## Dropped

- A `RepoName` type separate from `Channel`. The rule is the same as the
  channel name rule, and a second type gives two rules to keep equal.
- Storing `Overrides::channel` as a `Channel`. It changes each caller of
  `settings::load` for no new check: the text is checked at the edge and
  again in `settings::load`.

## Also in this change

`url_paths_tests.rs`: the doc comment of `check_line` is on its function,
the stale `ALLOWED` entry (`the scheme must be https`) is removed, a test
fails on each `ALLOWED` entry that matches no line, and `strip_comment`
ignores `//` in a string literal.
