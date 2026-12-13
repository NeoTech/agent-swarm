# 496: coor join --interactive

Issue: NeoTech/agent-swarm#496. The maintainer decided (2026-12-13): no new
command `coor setup`; the first setup is `coor join --interactive`, with the
convention of #498. The checks that need no person also run in the normal
`coor join`. The issue worker decided the other points below.

## Chosen

- **The normal join keeps stdout and its exit codes.** The new lines
  (`tools:`, `version:`, `host label:`, `preflight:`, `next:`) go to stderr,
  after the stdout output of earlier versions. Why: scripts and agents read
  stdout, and a unit test pins the stdout text of `onboard`. A build of
  `main` and this build give the same stdout, stderr, exit code and files
  for each failed run (see the PR); only `--help` and the error of a
  missing repository changed.
- **A check never changes the exit code.** A missing `tmux` on a CI host or
  a broker that does not answer `/health` must not break a script that
  worked before. The lines are information. A failed write of a line is
  ignored.
- **The lines come after a successful join only.** An error path (refused
  sign-in, failed doctor, conflict) prints the same error as before and no
  new line.
- **Tools:** a scan of `PATH` for `claude`, `codex`, `tmux`, `git` and
  `gh`. No program runs. On Windows also `.exe`, `.cmd` and `.bat`.
- **Version:** `update_order::check_target`, the compare of the remote
  update (#274), with the `/health` answer. An older `coor` gets the line
  `run coor self-update --to <tag>`. A newer `coor` gets "no downgrade".
- **Preflight:** `coor preflight --no-report --home <settings>`. A join is
  not the start of an agent, so it sends no agent status. The check runs
  the usage command of the tool as `coor preflight` does.
- **Host label:** the opaque `[host] label` of #364 and #438 (not the
  `HOST_LABEL` of `agent.env`, which comes from `HOSTNAME`). No flag existed,
  so `--host-label <label>` is new. It writes the key line by line after the
  join (`replace_private`); the result must parse and pass
  `host::load_config`. The check shows the label with `peek_label`, which
  writes no file.
- **--keep-token.** With settings of this channel and a stored token,
  `--interactive` asks "Sign in with GitHub again". Rule 1 of #498 needs a
  flag for each question, so `--keep-token` is the flag for "no". The kept
  token was never tracked by `issued`, so no error path revokes it.
- **The access request.** The sign-in comes before each write, so a request
  that waits writes nothing. `--interactive` prints the text of the broker,
  the next step ("after the approval, run the same coor join command
  again") and exits with code 1. The normal join keeps its error line, which
  already names the admin command, and exit code 1. `access::waiting` reads
  the state for `coor join` and `coor agent new`.
- **A failed doctor with --interactive** is a line and exit code 1, as in
  `coor agent new`. The offer of the first agent stays. The normal join
  keeps the error of today.
- **The first agent.** One question for the name; an empty answer prints
  `next: coor agent new <name> --mode wrap|headless`. A name calls
  `agent::new_interactive` with the same `Prompter`: no second reader of
  stdin (#497). It has no flag: the flag form is `coor agent new`. Not on
  Windows: there only the line.
- **One stdin lock in main.** `with_io` in `main.rs` gives `join` and
  `agent` the stdin reader, stdout and stderr.
- **The deny list.** `Bash(coor join:*)` is already in `tool_session::DENY`,
  so an agent session can run neither form. No change: `coor join` signs in
  as a person and must stay out of a session.
- **Help text.** `coor join --help` has its own `--interactive` text: the
  shared `INTERACTIVE_HELP` names `--token-file` and `--token-stdin`, which
  `join` does not have.
- **A missing repository** keeps its text and exit code 2 and adds
  "coor join --interactive asks for it".
- **The split of join.rs** (400-line rule): `discover.rs` (`.coor.toml`),
  `flow.rs` (the run and its parameters), `guided.rs` (`--interactive`),
  `checks.rs` and `host_config.rs`.

## Dropped

- **The check lines on stdout.** They break a parser of the stdout text.
- **A failed check as exit code 1.** See above.
- **Preflight with a report to the broker.** A join is not an agent start.
- **A question for the broker URL when `.coor.toml` is missing.** The error
  already names `--worker-url` and the owner checklist.
- **A test with an HTTPS mock broker.** The CLI trusts only the webpki
  roots, and a trust override for a test certificate would be in the
  release binary. The pseudo-terminal test uses a closed port; the unit
  tests give a fake sign-in.
