# 696: look for work before a model session starts

- **Status**: proposed (taken by agent uma-tnancy).
- **Issue**: NeoTech/agent-swarm#696.

## Chosen

1. **Off without the setting.** `WORK_CHECK=builtin` or `WORK_CHECK=<command>`
   turns the check on. The built-in check sees one repository. An agent with work
   in a different place would stop without a word if the check was on for all.
2. **In doubt, the session starts.** A failed program, no answer in 120 s, an
   answer that coor cannot read, a PR list that can be cut, a clock that went
   back: each of them starts the session and logs the reason.
3. **The built-in check counts only after `RESULT: IDLE`.** A session with a
   different end (`DONE`, `STOPPED`, a time limit) can have left work that no list
   shows, for example a claimed issue with no pull request. So the first session
   after such an end always runs. A command of the owner has no such rule: the
   owner knows what it reads.
4. **The commands of coor are the check.** `coor next --dry-run` and `coor digest
   --help-wanted` run as child processes and take no lease. Thus the check and
   the session use the same rules. The review list is the help-wanted list:
   `coor queue review` orders the slots of PRs that an agent names, and does not
   find a PR.
5. **Agents can share one GitHub account.** An own PR with the `Agent:` line of a
   different agent does not count. A PR with no such line counts.
6. **News since the start of the last session, not its end.** A review that came
   while the session ran can be unread. A comment with the `Agent:` line of this
   agent is no news.
7. **No shell for the command.** coor splits the value at spaces. It works the
   same on Windows, and `agent.env` permits no quotes in a value.
8. **The status is `sleeping` with a text.** The broker needs no change, and an
   older console shows it. `coor status` has only `set` and `clear`, so the
   consoles are the place where a person reads it.

## Dropped

- **A new status state.** An older broker refuses it.
- **The check before the preflight.** The issue asks for the other order. The
  preflight can wait for a limit, and then no check is necessary.
- **The message wake in the sleep after a session.** The issue asks for it with
  no work only. `SLEEP_S` and `IDLE_SLEEP_S` keep their meaning.

## Limits

- The idle sessions after `RESULT: STOPPED` still run with the built-in check.
  The longer wait of #682 covers short ones in a row.
- An own PR that stays blocked starts a session in each round, as before.
- Each check makes some GitHub requests. `IDLE_SLEEP_S` sets how often.
- The saving on a real host is not measured.
