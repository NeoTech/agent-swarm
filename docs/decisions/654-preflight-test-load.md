# 654: the agent run tests do not depend on the load of the computer

Issue: NeoTech/agent-swarm#654.

## Decision

- `Agent::with_preflight` in `cli/tests/common/agent_run.rs` makes an agent
  with `PREFLIGHT=on` and no host limits in its `config.toml`. A test that must
  get past the host checks uses it. The helper was in `agent_run_settings.rs`
  for two tests.
- `coor preflight` does not change. The limits are in the config that a user
  can write, so the tests run the same code as a real agent.

## The tests that start the loop with `PREFLIGHT=on`

| Test | Before | Now |
| --- | --- | --- |
| `the_preflight_uses_the_login_folder_of_tool_config_dir` | default limits: fails at a high load | no host limits |
| `a_pause_file_that_comes_during_the_preflight_starts_no_session` | default limits: fails at a high load | no host limits |
| `a_new_codex_folder_gets_its_first_session` | no host limits | no change in behaviour |
| `a_relative_login_folder_is_checked_in_the_clone` | no host limits | no change in behaviour |
| `a_preflight_wait_starts_no_session` | the disk limit makes the WAIT; each WAIT was accepted | the test asks for `low disk`. The disk check is the first one, and the first WAIT wins |
| `a_preflight_error_logs_the_reason_from_its_stderr` | not affected: the bad config stops the preflight before the host checks | no change in behaviour |

The load check keeps its own test: `each_host_check_compares_its_limit` in
`cli/src/preflight_tests.rs`. It gives the load as a value.

## Dropped

- A variable that gives the preflight a false load. It is test code in the
  product, and a user could turn off the check without a trace.
- A longer wait in the tests. The next try is after 300 seconds, and the load
  can stay high.
