# 579: the open cases of the preflight gate of `coor wrap`

Status: taken by an agent for issue #579. The maintainer can change any
item. The base rules are in [541-wrap-preflight.md](541-wrap-preflight.md).

## Chosen

1. **A check in flight counts after the change to typed delivery.** The
   channel gate gives its running check to the typed gate before the first
   task goes there. A `WAIT` sets the retry time. A `READY` gives the level
   only: it was run for a task of the channel, so the typed task gets its own
   check. The last level line that no channel server read goes to the typed
   gate too, not to the typed feed. The typed gate gives it before the level
   of the check in flight. Else an old `full` can come after a new
   `review-only`. The typed gate takes the line and the check under one
   lock: with two locks, a change between them gives the check first and the
   old line at the next poll.
2. **The age of a `READY` starts when its check ends.** The thread of the
   check measures its time. The time of the poll does not count, because the
   gate does not poll while the channel is away. A `READY` that is too old
   at its first poll permits no task and tells no level: the next check
   decides both. Else a `WAIT` can follow the notice that the agent can take
   new issues.
3. **Nudges next to each other are one task** in the channel delivery. The
   event has the envelope of the newest one. The same is true for the nudge
   that replaces the held tasks before a stop order.
4. **The check does not get the environment markers of the other tools.**
   `coor wrap` starts the tool, so it knows the tool. A marker of the shell
   around it says nothing. The markers of the started tool stay.
5. **An older held message after a stop order** was fixed in #557 (item 4 of
   the record of #541).
6. **A lost level line that gets a late Enter** removes its queued copy. When
   that Enter does not go (a key came first), the line waits again.
7. **A text `HOLD`, `STOP` or `FREEZE` to a group does not wait for the
   gate.** It gives the fixed nudge, as the typed command does. A group text
   can name a different agent. The cost is then one nudge, and the held tasks
   come as one nudge.
8. **A new task goes in its own message.** A direct message that starts with
   a stop word goes past the gate with all its text. coor does not split the
   text: it cannot know where the order ends. The documents say so.
9. **A `GO` or a `resume` ends the retry time.** The next check decides, so
   an operator pause still holds. It counts for a direct text `GO`, and for a
   typed `go` or `resume` to the agent, its group or `all`, with any argument
   (coor does not know its display name). A check that began before the `GO`
   can give an old `WAIT`: the gate then checks again at once, one time. A
   `resume` to `all` still gives no nudge.
10. **A broken link above the session folder is no first run.** The nearest
    parent that exists must be a folder that coor can reach.
11. **A `path` that the user set must exist.** Else a wrong `path` would turn
    the usage check off with no end. An empty folder at `path` is a first
    run. The default folder does not have to exist.
12. **The check gets the broker, the channel and the agent id of the start.**
    A change of `config.toml` during the session does not change them. The
    limits of `[preflight]` are still read for each check.
13. **The warning of a broker with no preflight route is shown**: in the log
    for each check, and on stderr at the start, also with `WAIT`. The other
    stderr lines of a check with a valid result are not shown.
14. **Session files with no usage line: the retry is at most 60 s**, in each
    `coor preflight`. The end of one turn gives the line. The text of a held
    start says to run codex one time by hand.
15. **`coor agent run` gives `--allow-no-session` too.** Its first session of
    a new Codex folder makes the first session file. The loop log says that
    the usage is not known yet. Each other check stays.
16. **A relative `TOOL_CONFIG_DIR` starts in the clone**, for the preflight
    and the tool check of `coor agent run`. The session runs in the clone, so
    the checks read the login that the session uses. Before, they read a
    folder of that name in the start folder of the loop.

## Dropped

- To end the start with an error for a marker of a different tool (case 4):
  a start from an agent shell is normal, and the error helps no one.
- To let a `READY` of the channel permit the first typed task: the first
  typed task can be a different one.
- A nudge for a `resume` to `all`: it is a change of the nudge rules, and
  the held tasks come after it.
- A first run with a `path` that does not exist: coor cannot tell a new
  folder from a wrong path.
