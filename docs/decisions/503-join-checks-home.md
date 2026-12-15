# 503: Join checks wording, PATH test, and uniform `--home` tilde rule

Issue: NeoTech/agent-swarm#503 (found by the review of PR #502).

## Chosen

1. **"no agent tool" in join docs and help text.**
   `preflight_checks::Host::measure()` runs `df` (and `vm_stat` and `sysctl` on
   macOS) via `PATH`, matching `coor preflight`. Hardcoding absolute paths like
   `/bin/df` or `/usr/sbin/sysctl` varies across Linux distributions, Nix/Homebrew
   setups, and Windows. Updating the join docs (`docs/install.md`,
   `docs/interactive.md`), `coor join --help` (`cli/src/join.rs`), and
   `cli/src/join/checks.rs` to state "no agent tool" (and note the host
   utilities) keeps the host check portable and aligns the text with the code.

2. **Test real `PATH` lookup in a subprocess and keep the absolute-path binary check in the unit test.**
   In `cli/src/join/checks_tests.rs`, `checks::report` only passes `&env` to
   `tools_line`; `Command::new(...)` reads the process's real `PATH`, so planting
   `claude` in a fake `env` closure proves nothing. We kept the absolute-path
   `probe-binary` check in `the_checks_of_a_join_start_no_tool_and_write_no_file`
   (since `[preflight] binaries` with an absolute path does not need `PATH`),
   dropped the misleading fake-PATH marker scripts for `claude`/`codex` there,
   and added `join_runs_no_planted_claude_gh_or_configured_binary_on_real_path`
   in `cli/tests/join_interactive.rs` spawning `coor` with real `PATH` and
   `CLAUDECODE=1`.

3. **Move `expand_home` to `settings::home_dir` (and apply it in `session_guard` and `agent new --mode wrap`).**
   Before, `expand_home` lived only in `cli/src/join/flow.rs`, so `coor doctor
   --home '~/x'` treated `~` literally. Moving `expand_home` to
   `cli/src/settings.rs` and calling it in `settings::home_dir` gives one rule
   for `--home` and `COOR_HOME` across every command (`~` and `~/...` expand
   from `HOME`/`USERPROFILE`; other `~user` forms fail with exit code 2). Calling
   it in `session_guard::refusal` and `agent/new_wrap::plan` ensures neither the
   session guard nor `coor agent new --mode wrap --home` diverges.

## Dropped

- Hardcoding `/bin/df`, `/usr/bin/vm_stat`, `/usr/sbin/sysctl` in `preflight_checks.rs`:
  rejected as non-portable across Unix distributions and Windows.
- Mutating process-wide `PATH` inside the unit test `checks_tests.rs`:
  rejected because Rust runs unit tests in parallel in one process.
