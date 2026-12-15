# 498: --interactive for the setup commands

Issue: NeoTech/agent-swarm#498. The maintainer listed the remaining setup
commands (`coor agent service install`, `coor install`, `coor admin` setup
parts, `coor token issue`, and `coor runner` `add` and `labels`) and defined
the seven rules in [docs/interactive.md](../interactive.md).

## Chosen

- **All commands read stdin through `main::with_io`.** `coor install`,
  `coor admin`, `coor token` and `coor runner` now use `with_io` just as
  `coor join` and `coor agent` do, passing the one locked `stdin` reader into
  `Prompter::new(stdin)`.
- **Non-terminal and missing-flag errors keep existing prefixes.** Every
  existing assertion on error text stays intact; missing-flag messages append
  `; --interactive asks for it on a terminal`. Without a terminal on stdin
  and stdout, `--interactive` fails with `prompt_ui::no_terminal` (exit 2).
- **`coor admin` setup scope.** Guided mode covers `coor admin cloudflare`
  (`init`, `rotate`, `teardown`, `status`) and `coor admin login` (`setup`,
  `on`, `off`, `status`), as well as `coor admin --interactive` to pick
  between `cloudflare` and `login`. Flags given with no action stay: the
  guided run offers only the actions that accept them (`--confirm` gives
  `teardown`, `--revoke-bootstrap` gives `init`, `--name` gives `teardown` or
  `status`; for `login`, `--name`, `--account` and `--rotate-secret` give
  `setup`). A teardown checks `--confirm` again after it asks for the Worker
  name, so a different name asks the typed check. A delete or a remove asks
  "Delete this Worker?" or "Remove these services?", not "Write these
  settings?". Daily operational subcommands (`access`,
  `console`, `profile`, `alias`, `notes`, `audit`, `queue`) do not take
  `--interactive`.
- **Single-account skip.** For `coor install`, `coor admin cloudflare` and
  `coor admin login setup`, when `cloudflare.json` holds only one eligible
  account, `--interactive` selects it without asking and prints it in the
  confirmation summary. When more than one entry exists, it asks with
  `Prompter::choose`.
- **Tokens and OAuth secrets stay out of `Prompter`.** Neither Cloudflare API
  tokens, broker tokens, admin secrets, nor GitHub OAuth credentials appear
  in questions, summaries, or logs. `coor admin login setup --interactive`
  confirms the non-secret target values first, then delegates to the
  existing hidden `rpassword` prompts.
- **No network or disk write before confirmation.** Every mutating
  `--interactive` flow (`install`, `token issue`, `admin cloudflare
  init|rotate|teardown`, `admin login setup|on|off`, `agent service
  install|remove`, `runner add`, `runner labels`) shows its summary and calls
  `Prompter::confirm` before any file write or broker/Cloudflare request.
  `coor runner add|labels --interactive` checks `features::require_on` only
  after confirmation.
- **Deny list already blocks agent sessions.** `tool_session::DENY` and
  `session_guard::ROUND` already block `agent`, `install`, `admin`, `token`
  and `runner`.
- **A guided service dry run behaves as a plain dry run.** `coor agent
  service install --interactive --dry-run` shows the unit and the warning
  about a missing tool, and exits 0, as without `--interactive`. Only a real
  install refuses a missing tool, before the confirmation (review of PR #505).
- **`coor runner add` stays Unix only.** The guided form refuses it on
  Windows before a question, as `launch::no_host` does without
  `--interactive`. Its tests are split: the `add` test runs on Unix only, the
  `labels` test runs on each platform.

## Dropped

- **`--interactive` on daily operational `coor admin` subcommands** (`access`,
  `console`, `profile`, `alias`, `notes`, `audit`, `queue`) and operational
  `coor runner` subcommands (`serve`, `remove`, `list`, `enrol`, `approve`,
  `grant`, `revoke`, `config`): the issue scopes `#498` to the setup forms
  and explicitly names `coor runner` (`add` and `label`).
- **Prompting for every optional tuning flag.** Flags like `--ttl-days`,
  `--rate`/`--streams`/`--leases` (`token issue`), `--force` (`install`),
  and `--ttl` (`runner add`) stay optional CLI flags and show their active or
  default values in the confirmation summary.
