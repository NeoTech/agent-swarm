# 482: A script for the live test of `coor wrap`

Status: taken by the closer of #482 alone (Autonomous Work Law). The
maintainer decided the goal on #482: put the live test protocol into a
script of this repository and run it on a release build before the fleet
installs the build. The details below can change.

## Chosen

1. **The mock broker of `cli/tests/common` runs as an ignored test**
   (`cli/tests/wrap_live_broker.rs`, test `wrap_live_broker`). The issue
   names this broker. An ignored test reuses it with no copy and no new
   binary target, and `cargo test -- --ignored --exact` starts it. The
   script talks to it through command files in a folder (`push`, `revoke`,
   `stop`), one tab-separated line each. The broker writes the answer to a
   `.done` file. A file needs no new port, no new dependency and no shell
   quoting of JSON.
2. **Messages come from the broker, not from `coor send`.** The
   `direct-old` case needs a broker time 20 minutes ago, and the sender
   cases need a fixed `from`. The broker sets both.
3. **The end of the monitor is a refused token.** `revoke` removes the
   token of the agent and drops each stream. The monitor connects again,
   gets 401 and ends, as with a revoked token on the real broker.
4. **Three sessions.** `when_busy = "hold"` and a session with permission
   questions need settings of their own. The other 14 cases share one
   session, in an order that keeps the 60-second gap between two nudges,
   and with `monitor-end` last.
5. **Evidence: the wrap log first, the transcript second.** As the issue
   says. A token in each message finds its lines. The reply of the model is
   not checked.
6. **The script plays the person in three places only**: the folder trust
   question of a new work folder (default answer), the text of the user in
   the field (`user-text-held`), and Escape on the permission dialog. It
   does not accept the `--dangerously-skip-permissions` warning: that is a
   choice of the person.
7. **Two shell files** (`wrap-live-test.sh` and `wrap-live-test-cases.sh`):
   the 400-line rule of AGENTS.md.
8. **A CI test of the script with no tmux and no login**
   (`scripts/wrap-live-test.test.mjs`): syntax, options, the case list, a
   function and a row in `docs/wrap-test.md` for each case, and the step
   in `docs/release.md`.

## Dropped

- **A new `coor` subcommand or a separate mock broker binary.** The mock
  broker is test code; a product command would ship it.
- **A CI job.** The run needs a Claude login and tokens; the issue says it
  is not a CI job and adds no Actions trigger.
- **A check of the reply of the model.** The model can answer in many
  ways; the log and the transcript show the delivery.
- **The default tmux server.** The issue asks for a server of its own, so
  that the run never touches the sessions of a person.
