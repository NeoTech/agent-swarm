# 286: `coor preflight --tool` with built-in usage profiles

- **Status**: taken by the issue worker (coor286-mkinney). The maintainer
  can change each point.
- **Replaces**: the hook of #265 (`preflight_hook`, `hook_timeout`) and
  the closed #285.

## Chosen

- `--tool claude|agy|codex|grok` names the CLI program, not the model. The
  default is `claude`. The environment markers win over the default. A
  `--tool` that the markers contradict gives `WAIT tool mismatch: ...`
  (no retry: a person must fix the loop). When the markers show more than
  one tool and no `--tool` is given, the result is `WAIT tool unclear`.
  When `--tool` is one of the tools that the markers show, it is used: a
  tool that runs inside another tool's shell inherits its markers.
- Markers: `CLAUDECODE` (claude), `CODEX_SANDBOX` and `CODEX_THREAD_ID`
  (codex). No marker of agy or grok is known, so these have none. An
  operator adds one with `markers = [...]`. A marker counts only when it is
  set and not empty.
- The profiles are code (`preflight_tool.rs`). `[preflight.usage.<tool>]`
  in `config.toml` changes one field at a time. Unknown keys and unknown
  tools are refused (`deny_unknown_fields`).
- The parsers are fixed formats, not regular expressions: `used-lines`
  (`<limit>: <n>% used · resets <time>`) and `remaining-tabs`
  (`<pool>\t<limit>\t<n>%|disabled\t<RFC 3339>`). No new dependency (the
  repository has no regex crate). The limit names, the pools and the
  format are settings, so a changed label needs no new release.
- claude reset times (`Dec 3, 3:10pm (America/Los_Angeles)`, or a time
  only) are read with `jiff` in the named time zone. The year is not
  printed: a date more than 30 days back is in the next year. A time only
  is the next such time. An unknown form gives no reset time, so the retry
  is 600 s. `jiff` was optional (console only); it is now a normal
  dependency. It and its tz crates are already in `Cargo.lock`
  (jiff 0.2.46, licence Unlicense OR MIT); no new crate.
- agy: the percent is the remaining part, so used = 100 - n. `disabled`
  means the limit does not apply to the pool, and the row is skipped. A
  pool with each limit disabled gives a WAIT (fail closed). `--model`
  selects the pools whose words are in the model name. Without `--model`,
  only the `Gemini Models` pool counts (`default_pool`), because agy runs
  a Gemini model by default. Dropped: each pool without `--model`. A test
  on a real host showed that it stops a Gemini agent when the Claude and
  GPT pool is empty (0 % remaining).
- claude (review of #286, checked on a real host): a login with no active
  5-hour window prints no `Current session` line. That line is optional.
  The `Current week (all models)` line is required (`required`), so a
  renamed or dropped week line gives a WAIT, not `READY full` (fail
  closed, delta review of #291). Model lines such as `Current week
  (Fable)` count too, and the worst percent decides. Dropped: a required
  `Current session` line (a healthy login waited for ever), and each line
  optional (the week limit could go unchecked). The real outputs are test fixtures
  (`preflight_usage_real_tests.rs`).
- Limits: used >= 85 % gives `READY review-only`, used >= 95 % gives WAIT.
  The retry is the time to the reset, at most 86400 (the broker limit),
  else 600 s. With more than one full limit, the latest reset gives the
  retry, because each full limit must reset first.
- A profile that could turn the gate off or panic is refused when
  `config.toml` loads (review of #286): a percent that is NaN, infinite or
  outside 0 to 100, `review_percent` above `wait_percent`, a `timeout`
  outside 1 to 3600 s. The shown percent is not rounded up to a limit
  (`94.6%`, not `95%`).
- On Windows, `Command` does not find an npm `.cmd` shim. No shell is used,
  so the operator gives `claude.cmd` in `command`. The failure is a WAIT
  (fail closed).
- Each failure (timeout 30 s, exit code not 0, a command that cannot
  start, a missing limit line, a percent outside 0 to 100) is
  `WAIT usage: <why> retry=600`.
- The command runs as argv (no shell) through `run_limited`, in a process
  group of its own on Unix, so the timeout also kills its children. Its
  stderr goes to the stderr of `coor preflight` (diagnostics stay
  visible).
- The usage command runs only when the host checks pass, as the hook did.
- codex and grok are skipped. stderr gets
  `preflight: usage: not checked (<reason>)`. The stdout line stays the one
  result line of section 25, so loops that read it do not change.
- An old `preflight_hook` key is refused: `coor preflight` gives a
  preflight error that names the removed key, and the other commands
  refuse the unknown key. A silently ignored hook could give READY where
  the operator expected a check.

## Changed later

- The required `Current week (all models)` line and the WAIT for a claude
  output without a known line are replaced by
  [435](435-usage-unknown.md): *usage unknown* does not wait.

## Dropped

- Regular expressions in the profile: they need a new dependency.
- Reading the Codex session files or the grok billing endpoint: too old
  for a gate, or the credential of a different program.
- A default pool for agy without `--model`: a wrong guess could say READY
  for an empty pool.
- A `local` profile and the CPU temperature: out of scope (later issue).
