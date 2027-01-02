# coor wrap: type nudges and direct messages into a session

`coor wrap` starts a coding tool in a pseudo-terminal that coor owns
(NeoTech/agent-swarm#446). The keys, the screen and the window size of the
user pass through. coor also runs the one monitor of the agent. When a
message for the agent arrives, coor types a line into the input field of the
tool, so that an idle session reads its messages. An operator does not have
to relay them.

```text
coor wrap [--tool <tool>] [--deliver <type|channel>] [--headless [--no-remote-control]] [settings] -- <program> [args...]
```

To make the folder of a wrapped agent (its COOR_HOME, token, `[wrap]` table,
work folder, skill and a start script) in one step, use
`coor agent new <name> --mode wrap`. See
[coor agent new](agent.md#coor-agent-new).

- `<program>` is the tool (for example `claude`) or a script that ends with
  `exec claude ...`. coor does not read the options of the program. Each word
  after `--` goes to the program.
- `--tool <tool>`: the name of the tool profile (see
  [Tool profiles](#tool-profiles)). The default is the file name of
  `<program>`.
- `--deliver <type|channel>`: how a line reaches the tool. The default is
  `deliver` of `[wrap]`, else `type`. `channel` sends each line as a Claude
  Code channel event and types nothing (see
  [Channel delivery](#channel-delivery)). Only for the `claude` profile.
- `--headless`: run the tool in a terminal that only coor holds (see
  [Headless](#headless)). `--no-remote-control` then turns the remote control of
  the tool off.
- `[settings]`: `--home`, `--worker-url`, `--channel` and `--agent-id`, as for
  each command. The settings folder is `--home`, then `COOR_HOME`, then
  `~/.coor`. The folder needs an agent id and a token for the channel.
- The program gets `COOR_HOME` (the settings folder, as an absolute path)
  and `COOR_WRAP_LOG` (the log file). A settings flag of the command line
  also goes to the program as its variable (`COOR_WORKER_URL`,
  `COOR_CHANNEL`, `COOR_AGENT_ID`).
- The exit code is the exit code of the program. It is `1` when a signal
  ended the program.
- coor exits with `2` only when it refuses before the start: bad options,
  bad settings (also an unknown key in `[wrap]`), no agent id or no token,
  a [deny policy](#deny-policy) that coor cannot apply to the tool, or a
  monitor that ends at once (for example a second monitor on the same
  cursor or a refused token). A broker that coor cannot reach is no refusal.
  With `[wrap] preflight` on (the default) and a tool that preflight knows,
  the start waits: coor writes `coor wrap: preflight WAIT broker unreachable`
  and tries again each 60 s until the broker answers. Else the program starts
  and the monitor connects again, as `coor monitor` does.
- A new Codex folder with no session file does not hold the start (#541). The
  file cannot exist before the tool runs once. coor writes one line to the
  log and to stderr: the usage is not known yet.
- coor exits with `1` when it cannot start the program (for example an
  unknown program name), open the pseudo-terminal or open the log file.
- A headless session of `coor agent run` cannot run `coor wrap`.

## Start examples

```sh
# The settings folder ~/.coor:
coor wrap -- claude

# A different settings folder:
coor wrap --home ~/.coor-reviewer -- claude --model opus

# A script that sets up the session and ends with `exec claude ...`.
# The profile name comes from --tool, because the file name is run:
coor wrap --tool claude -- ./run.sh

# The folder of an agent that `coor agent init <name>` made:
coor wrap --home ~/agents/<name>/coor -- claude
```

Stop `coor agent run` and its service on that folder first. The loop holds
the monitor of the folder, so `coor wrap` cannot start its own.

A shell alias wraps each start of the tool:

```sh
alias claude='coor wrap -- claude'
```

On start, coor writes one line to stderr and to the log, for example:

```text
coor wrap: log /home/me/.coor/wrap/monitor.log · tool profile claude · 1 direct sender(s), typed during a turn · types a nudge like a direct message
```

Before that line, coor writes one line about the [deny policy](#deny-policy).

## Deny policy

`coor wrap` gives the tool a list of commands that it must refuse
(NeoTech/agent-swarm#522). You write the list one time, in the `config.toml`
of the agent. coor writes it in the rule format of the tool at each start.

**These rules are a guard rail, not a sandbox.** The tool itself applies
them, and it looks at the text of a command. The real limit is at GitHub: a
branch rule on the default branch, and an account or a token with few rights.
Set these first, then run `coor doctor --github` with the login of the agent
([doctor](doctor.md#check-the-limits-at-github)).

### The baseline

The baseline is on for each start. Remove an entry only by its name:

| Name | Refused commands |
| --- | --- |
| `force-push` | `git push --force`, `-f`, `--force-with-lease`, `--mirror` |
| `push-default-branch` | `git push origin main` and `master`, also as `HEAD:main` |
| `push-upstream` | `git push upstream` |
| `pr-merge` | `gh pr merge` |
| `pr-close` | `gh pr close` |
| `issue-close` | `gh issue close` |
| `repo-delete` | `gh repo delete` |
| `reset-hard` | `git reset --hard` |
| `sudo`, `su`, `doas` | the command of that name |
| `curl`, `wget` | the command of that name |
| `ssh`, `scp`, `sftp`, `rsync`, `ftp`, `lftp`, `telnet`, `nc`, `ncat`, `socat` | the command of that name |

coor does not read the name of the default branch. It knows `main` and
`master`. For a different name, add the command:
`commands = ["git push origin trunk"]`.

### The settings

```toml
[wrap.deny]
baseline = true              # false: no entry of the baseline
allow = ["curl"]             # baseline entries to remove, by name
commands = ["npm publish"]   # more refused commands, as command prefixes
unguarded = []               # tools that can start with no deny rules
```

- A command of `commands` is a prefix: `npm publish` also refuses
  `npm publish --tag next`. Its words can have letters, digits and
  `-_./:=+@%`. Each other character is an error, so that no text can leave
  its rule.
- An unknown key or an unknown name in `allow` is an error (exit 2).

### The rules of each tool

| Tool | How it gets the rules |
| --- | --- |
| `claude` | The option `--disallowedTools` with one rule `Bash(<command>:*)` for each command, at the end of the program words. Some entries also have wildcard rules, for example `Bash(git push * --force*)`. |
| `codex` | The file `coor-deny-<id>.rules` in `$CODEX_HOME/rules` (default `~/.codex/rules`), with one `prefix_rule` with the decision `forbidden` for each command. Each settings folder has its own file. |
| each other tool | coor knows no rule format. |

**coor refuses the start (exit 2) when it cannot apply the rules.** The
monitor does not start either. This occurs when:

- the tool has no known rule format. The message gives the line for
  `unguarded`. For a start script, give `--tool claude` or `--tool codex`;
- coor cannot write the Codex file, or `codex execpolicy check` does not run,
  does not read the file, or does not refuse the first command of the policy;
- the program words for `claude` have a bare `--`. Claude Code would read the
  rules after it as text.

With `baseline = false` and no `commands`, or with the tool in `unguarded`,
the tool starts with no rules. coor then removes its own Codex file.

### The policy version

The start line names the version of the policy: 8 hexadecimal digits from
the rules. Agents with the same rules have the same version:

```text
coor wrap: deny policy 1a2b3c4d: 30 command(s), given with --disallowedTools (a start script must pass its arguments to claude)
coor wrap: deny policy none: 'grok' is in 'unguarded' of [wrap.deny]
```

The stream of the monitor sends the version to the broker, and `coor who`
shows it: `wrap (claude, nudges on, deny 1a2b3c4d)` or `deny none`. The
value is what the client says. It is display only. A newer `coor` can have a
different baseline, so the version can change with an update.

### Limits of the deny policy

- The rules look at the start of a command. A script, an alias, a different
  program that does the same work, or an unusual word order can pass, for
  example `git push --set-upstream origin x --force` in Codex. Claude Code
  also has the wildcard rules, so it refuses more word orders.
- A start script for `claude` must pass the added options: end it with
  `exec claude ... "$@"`. coor cannot see if it does. `coor who` then shows
  a version although the tool got no rules.
- A start script for `codex` must not set a different `CODEX_HOME`: coor
  writes the file for the `CODEX_HOME` of its own environment.
- Codex reads each file in the `rules` folder. The rules thus also apply to
  each other Codex session with the same `CODEX_HOME`, also without
  `coor wrap`. Use one `CODEX_HOME` for each agent to keep them apart. When
  you delete a settings folder, delete its `coor-deny-<id>.rules` file too.
- coor applies the rules at the start only. A change of `[wrap.deny]` needs a
  new start.
- `coor agent run` (the headless loop) does not use this policy.

## The monitor and the log

`coor wrap` runs the one monitor of the agent in its own process. It appends
each line of the monitor to `<home>/wrap/monitor.log`: the JSON lines of the
messages and the `coor monitor:` diagnostic lines. The lines of `coor wrap`
itself start with `coor wrap:`. The log grows without a limit. Remove or
rotate it when no `coor wrap` runs on the folder.

The log holds the text of each message, direct messages too. On Unix,
`coor wrap` makes the `wrap` folder with mode 0700 and the log with mode
0600. It sets these modes on an old folder or log that has a wider mode.
It refuses to start when the folder or the log is a symbolic link, is
owned by another user, or the log is not a regular file (#452).

- **Do not start `coor monitor` in a wrapped session.** The monitor of
  `coor wrap` holds the cursor of the settings folder. A second monitor on
  the same cursor exits with code 2. Read the log file instead.
- A different monitor that already runs on the folder stops `coor wrap`
  before it starts the program (exit 2).
- The monitor uses the cursor of the folder, as `coor monitor` does. A
  folder with no cursor starts at the newest message. A cursor that is too
  far behind moves to the last page, and one log line names the skipped
  range. The skipped direct messages stay unread in `coor inbox`.
- The monitor holds each message line and each cursor move (also the move to
  the last page) until the program runs (#546). A
  start step after the monitor start that fails (the deny rules, the
  channel session, the start of the program) ends the monitor before its
  cursor moves. The next start gets the message.
- The monitor sends the heartbeat that keeps the leases of the agent alive.
- The stream of the monitor tells the broker that it is a `wrap` stream,
  with the tool profile (or none) and if nudges are on (#463). `coor who`
  shows it as `wrap (claude, nudges on)` in the `CLIENT` column, and the
  Fleet of `coor console` and of the web console shows the same text. The
  `direct_from` list is not sent: it stays in the settings folder. The
  value is display only and grants no authority. See
  [protocol](protocol.md#16-channel-presence), "Client kind".
- A lost connection does not end the monitor. It connects again, as
  `coor monitor` does, and writes a diagnostic line to the log.
- The monitor ends when the broker refuses the token, when a different
  monitor takes the cursor, or when a write to the log fails. Then:
  - The log gets the line `coor wrap: the monitor ended: <reason>`.
  - coor types one fixed line into the session, before each other waiting
    line and by the same rules (see [When coor types](#when-coor-types)):

    ```text
    [coor wrap] The coor monitor of this session ended. New messages do not arrive and leases are not renewed. Tell your user.
    ```

    The line has no reason and no message text.
  - The program continues, but no new message arrives and no heartbeat
    keeps the leases alive.
  - After the program ends and coor restores the terminal, coor writes
    the line `coor wrap: the monitor ended: <reason>` to stderr.

  Stop the session and start `coor wrap` again.

## Nudge

A nudge is one fixed line. coor types it and then Enter:

```text
[coor nudge] You have new coor messages. Read the new lines of <log>
```

The nudge has no text from a message. The session then reads the new lines
of the log by the normal rules: a message is data.

A line gives a nudge when it is for the agent:

- a message to the agent id;
- a message to a group (`group:<name>`) that the monitor prints;
- a broadcast to `all` whose body starts with the word `COUNCIL`;
- the broker line of the expiry of a lease that the agent held.

A different broadcast, a line of the agent itself and a diagnostic line give
no nudge. They stay in the log.

Nudges join: ten lines that arrive together give one nudge. Two nudges are at
least 60 seconds apart. After a nudge into a tool that writes to the screen,
the gap is longer (see [Bounds of a nudge](#bounds-of-a-nudge)). Set
`nudge = false` in `[wrap]` to type no nudge.

By default a nudge goes like a direct message: when the input field shows
and is empty, also while the tool writes to the screen (#477). Claude Code
2.1.346 updates the time of a running background agent each second (the
list below the input field), also when the session is idle (#476). Thus a
nudge reaches an idle session with a background subagent at once. A nudge
that waited 60 seconds for the gap comes for the earlier line, not for the
line that arrived last. `quiet_limit` keeps the old rule: the nudge waits
for a quiet tool. See [The quiet limit](#the-quiet-limit).

## Direct messages

A direct message is an order that coor types into the input field of the
receiver as a line of the user. It is the one exception to the rule "a
channel message is data". See the [threat model](decisions/19-threat-model.md),
section 13.

### The sender

```sh
coor send --direct --to <agent id> "Stop work on #612 and take #640"
```

`--direct` sends a normal message whose body starts with the word `DIRECT`. Use the
long agent id of the receiver (for example `gh-12345.worker-1`), as for each
direct message. `--direct` needs `--to <agent id>`: `all` or a group gives
exit 2. The broker needs no change.

Before you send, check that the receiver runs under `coor wrap`: run
`coor who` and look at the `CLIENT` column (#463). After the send,
`coor send --direct` reads the presence of the channel. When the receiver
has no `wrap` stream with a tool profile that is not stale, it prints a
note on stderr, for example:

```text
coor send: note: gh-12.worker-1 has no coor wrap stream: it gets the direct message only in its monitor log, not in the input field of its tool
```

The message is sent all the same, and the exit code is 0. A plain
`coor monitor` and the loop of `coor agent run` get the line only in
their log.

### The receiver

coor types the message only when each of these is true:

- The message is to the agent id of the receiver. A `DIRECT` message to a
  group or to `all` is not typed.
- The sender is in `direct_from` of the `[wrap]` table in the `config.toml`
  of the **receiver**. The default list is empty: no direct message is typed.
- The message is at most 15 minutes old by its broker time (`ts`). coor
  checks this when the message arrives and again when it types the line. A
  message that becomes too old while it waits (for example behind a dialog
  or a long turn) gets the nudge only.
- The message is a text message (`"kind":"msg"`) and has text after the word
  `DIRECT`.

A direct message that does not pass gets the nudge only. Its text stays in the
log.

```toml
[wrap]
direct_from = ["gh-12.coordinator"]
nudge = true
preflight = true     # false: no `coor preflight` before the start and before each task
when_busy = "type"   # or "hold": a direct message waits for a quiet tool (no limit)
quiet_limit = 0      # the longest wait of a nudge for a quiet tool, or false
```

`preflight` (#541) holds the start, and each nudge or direct message, while
`coor preflight` gives `WAIT`. With `nudge = false`, only the start has this
check: each direct message goes to the tool at once, in the order of its
`seq`, and a review-only line of the start stays valid for the whole session.

A `GO` or a typed `go` or `resume` ends the retry time of a `WAIT` (#579):
the next check runs at once and decides. A stop order (`HOLD`, `STOP`,
`FREEZE`, a typed `pause`) does not wait for the check. A direct message that
starts with a stop word goes to the tool with all its text, so send a new
task in its own message, not after the stop word. The checks use the broker,
the channel and the agent id of the start, also when `config.toml` changes.

Each check runs the `coor` file at the path of the start (#697). When
`coor self-update` or an update order replaces that file, a running `coor
wrap` goes on: the next check runs the new file. The wrap itself stays the old
build until you start it again. If the file is gone, the log says `coor wrap:
preflight: cannot run <path>` and the check gives `WAIT`.

While the session folder of `codex` has no session file or does not exist, the
usage is not known yet. This holds neither the start nor a task: the usage
check counts as `full`, and the log gets a line for each such check. Each
other check still applies. From the first session file on, the normal rule
applies. A session file that coor cannot read, one with no usage, and old data
give `WAIT usage unknown`. Session files with no usage line are tried again
after at most 60 s; if they stay so, run `codex` one time by hand. A `path` in
`[preflight.usage.codex]` must exist: else it gives the `WAIT`. If you set `unknown_action = "review-only"`, the
level is review-only also with no session file.

`direct_from` takes agent ids and web console senders
(`web-console-<user>`). `all` and `group:<name>` are refused. Use the long id
that the broker sets as `from`. The broker sets `from` of a web console
message to `web-console-<user>`; `web-console:<user>` is only the audit name.
coor reads the old spelling `web-console:<user>` in `direct_from` as
`web-console-<user>`. An unknown key in `[wrap]` is an error (exit
2), so that a wrong key name cannot turn a safety setting off without a
message.

The typed line is:

```text
[coor direct · from <sender> · seq <n> · <time>] <text>
```

- The header comes from the envelope of the broker (`from`, `seq` and `ts`),
  not from the body. The broker sets `from` from the token of the sender.
- coor replaces each control character, line end, tab and invisible format
  character with a space. Invisible characters are each format character
  (zero-width, direction and tag characters), each variation selector, the
  blank Hangul fillers, U+FFF0-U+FFF8, the private-use characters and the
  planes 4 to 14 (`cli/src/wrap/invisible.rs`). It joins runs of spaces. The text is one logical line of at most 2000 characters. On
  the screen of the tool, a long line can wrap onto more rows.
- At most 50 direct messages wait. A 51st message removes the oldest one from
  the waiting list and gives a nudge. The removed message stays in the log.
- The messages go in order and before a nudge. During a turn of the tool,
  each message goes into the input field when it arrives (see
  [During a turn](#during-a-turn)).

## When coor types

coor types a line only when each of these is true:

- The tool has a profile, and the input field of the tool shows on the
  screen.
- The input field is empty and has one row. A dim text counts as empty
  only when it matches a `hint` of the profile (#451), or when the profile
  has `dim_is_suggestion = true` and the field has no text that is not dim
  (#483). Each other dim text is text: a tool or a theme can draw text of
  the user dim. Text that a smaller window hides counts as text until the
  tool draws the field again.
- No dialog shows (for example a permission question), and no menu.
- The user pressed no key for 3 seconds.
- The last Enter of coor was at least 3 seconds ago.
- For a nudge and for the line of an ended monitor: the tool wrote nothing
  to the screen for 1.5 seconds, or lines waited for `quiet_limit` seconds
  (see [The quiet limit](#the-quiet-limit)). The default is 0: no wait, as
  for a direct message.
- With `when_busy = "hold"` or `input_when_busy = false`: each line waits
  until the tool wrote nothing to the screen for 1.5 seconds.
  `quiet_limit` does not apply.

Else the line waits. The order is: the line of an ended monitor first, then
the direct messages in the order of the log, then the nudge. A direct
message never goes before the line of an ended monitor: while that line
waits for a quiet tool, the direct messages wait too.

### How a line is sent

coor writes the line and Enter separately. Enter goes only after the check
of the field (see [During a turn](#during-a-turn)). The line goes in one of
two ways (#585):

- **As a bracketed paste**, when the tool has bracketed paste on (it wrote
  `ESC [ ? 2004 h`) and the profile has `bracketed_paste = true` (built-in
  `claude`). coor writes `ESC [ 200 ~`, the line and `ESC [ 201 ~` in one
  write. Enter is not in the paste.
- **As keys**, for each other tool.

Claude Code 2.1.354 to 2.1.356 left old text behind the paste mark when a
long line came as fast keys. The line then got no Enter and held each later
line. With a bracketed paste, the field shows only the mark.

In both ways, coor first replaces each control character of the line with a
space: `ESC`, CR, LF, Tab and the other C0 characters, DEL, and the C1
characters (also U+009B). Thus the text of a message cannot end the paste,
press a control key or send Enter. A part such as `[201~` stays as visible text. The
log has the line in the same form.

**While a paste of the user is open, coor sends nothing.** A paste is open
from its start (`ESC [ 200 ~`) to its end (`ESC [ 201 ~`), also when the
terminal stops for a long time between them. A start that stops after
`ESC [ 2` already counts, until the next byte of the user shows a different
sequence. Such a cut start can also be a report of the terminal (a cursor
position `ESC [ 20 ; 5 R`): Enter waits for the rest. After a report, coor
reads the field again, and Enter goes only if the field still shows the typed
line alone. While a paste is open, coor types no line
and no key, and it sends no Enter. A line of coor would go into the paste, and
its end would close the paste of the user. coor checks this again immediately
before it writes the line and before Enter. The messages wait, and the log
gets one line for the paste:

```text
coor wrap: a paste of the user has started and its end did not come yet: coor sends nothing to the tool until the paste ends. The messages wait
```

After the end of the paste, the usual rules apply: the field has text of the
user, so the messages wait until it is empty. If the end never comes, coor
continues to wait. It never ends the paste of the user.

coor knows the mode only from the output of the tool. It reads the mode
immediately before the write, not at the check of the field. A resize of the
window does not change the mode, also when it comes in the middle of a mode
change.

### A prompt suggestion

Claude Code 2.1.346 (recorded on 2026-12-13) can show a suggestion of a
next prompt in the empty field of an idle session after a turn, for
example `yes, write the tests`. It is dim text with the default colour, and
the cursor is at its start. Its text changes, so no `hint` can match it. A
typed character replaces it. Right or Tab takes it as normal text. Enter on
a field with only the suggestion does not submit it. When the field is
empty again, the suggestion comes back.

The built-in `claude` profile has `dim_is_suggestion = true`. A field with
dim text and no other text then counts as empty, and coor types its line.
The typed line replaces the suggestion. Enter goes only when the field
shows the typed line alone (see the check below). The field text of that
check has the dim text too. If the dim text stays next to the typed line,
coor sends no Enter. Thus coor never submits a suggestion or other dim
text.

Risk: if a tool with `dim_is_suggestion = true` draws text of the user
dim (#451), coor types its line next to that text and sends no Enter. The
field then holds both texts, and the user must remove the line of coor.
Claude Code 2.1.346 draws typed text normal, not dim.

`coor wrap` 0.1.16 has no `dim_is_suggestion` and types nothing while a
suggestion shows (#483). A workaround for 0.1.16: start Claude Code with
the environment variable `CLAUDE_CODE_ENABLE_PROMPT_SUGGESTION=false`. It
stopped the suggestions in a live run, also with
`"promptSuggestionEnabled": true` in the settings.

### During a turn

While the tool works on a turn, it writes to the screen (for example a
spinner). A direct message does not wait for the end of the turn: coor
types it when the rules above are true, without the 1.5 seconds with no
output (#464). By default a nudge does the same (#477). The tool gets the
line at its next step, as a message from a second session does. The line
does not interrupt the turn.

Claude Code 2.1.346 (recorded on 2026-12-12) shows its input field during
a turn. After Enter it keeps the line, shows it above the spinner with
`Queued`, and shows an empty field with the dim hint
`Press up to edit queued messages`. Thus a second direct message goes into
the same turn after the 3 seconds of the gap. Claude Code gives the queued
lines to the model after the next tool result.

- `when_busy = "hold"` in `[wrap]`: a direct message waits for 1.5 seconds
  with no output, as a nudge. `quiet_limit` does not apply then, also not
  to the nudge. Use it for a tool that loses input during a turn. The default is `"type"`.
  Each other value is an error (exit 2).
- `input_when_busy = false` in `[wrap.tool.<name>]`: the same for one tool.
  The built-in `claude` profile takes input during a turn.

The start line of the log tells the rule: `typed during a turn` or
`held during a turn`.

### The quiet limit

A tool can write to the screen also when it does not work on a turn.
Claude Code 2.1.346 draws the timer of a background subagent (and of a
background shell with a status line) each second, also while the session
waits for the user. Then the screen is never quiet for 1.5 seconds. On
2026-12-12 two nudges waited 26 and 37 minutes, until the subagent ended
(#477).

Thus, by default, the nudge and the line of an ended monitor do not wait
for a quiet tool: they go like a direct message
([decision of the maintainer](https://github.com/NeoTech/agent-swarm/issues/477#issuecomment-7661900282),
option 2). The key `quiet_limit` keeps the old rule, or a limit:

```toml
[wrap]
quiet_limit = 0      # seconds from 0 to 86400, or false for no limit
```

- `quiet_limit = 0` (the default): no wait for a quiet tool.
- `quiet_limit = false`: the old rule. A nudge waits for 1.5 seconds with
  no output, with no limit.
- `quiet_limit = 60`: a nudge waits for a quiet tool, but at most 60
  seconds.
- The rule is for the nudge and the line of an ended monitor, and only
  when direct messages are typed during a turn (`typed during a turn` in
  the start line). With `when_busy = "hold"` or `input_when_busy = false`
  there is no limit for any line: such a tool can lose input during a
  turn, and a line that goes into a turn is lost. The start line then says
  `waits for a quiet tool with no limit`.
- The time starts when a line begins to wait for any rule, not only for a
  quiet tool: time behind a dialog, behind text in the field or while the
  user types also counts. Thus a nudge that waited for a long text of the
  user can go 3 seconds after the user sends it, also when a turn starts.
- While lines wait, the time does not start again: when the line of an
  ended monitor goes after the limit, the direct messages and the nudge
  after it do not wait again. When coor types the last waiting line, the
  time stops. A line that arrives after that starts a new time.
- After the limit, the line needs only the other rules of
  [When coor types](#when-coor-types): the field shows and is empty, no
  dialog, no key for 3 seconds, 3 seconds after the last Enter, and the
  gap between two nudges (60 seconds, or longer after a nudge into a tool
  that writes: see [Bounds of a nudge](#bounds-of-a-nudge)). Enter has the same rules as for a direct
  message during a turn.
- With the default, the first nudge reaches an idle session with a
  background subagent when the field shows and is empty. A later nudge
  waits for the gap, which grows after each nudge into a tool that writes
  (see [Bounds of a nudge](#bounds-of-a-nudge)).
- Each other value (a negative number, more than 86400, a fraction, a
  text, `true`) is an error (exit 2).

coor cannot see from the screen if the tool works on a turn or only draws a
timer. Thus by default a nudge also goes into the input field during a
turn (with a limit: during a turn of more than `quiet_limit` seconds). Claude Code 2.1.346 keeps such a line as
`Queued` and gives it to the model at its next step (see
[During a turn](#during-a-turn)). The risk of a dialog that opens after the
check is the same as for a direct message during a turn. Set a higher
`quiet_limit` or `false` when this cost is too high for you.

The start line of the log tells the rule: `types a nudge like a direct
message`, `waits at most 60 s for a quiet tool`, or `waits for a quiet tool
with no limit`.

### Bounds of a nudge

A nudge that goes into a tool that writes to the screen has a cost (#486).
A person at the keyboard sees the `[coor nudge]` line appear in the input
field after 3 seconds with no key, also during a turn. Claude Code 2.1.346
queues the line. When the model runs one long command in the foreground,
Claude Code moves that command to the background about 17 seconds later,
so that the queued line can reach the model. The model reads the log and
can end its turn while the command runs. Each later nudge then starts a
new turn. In a test with one command of 200 seconds and a message each 20
seconds, this gave 5 nudges and 5 turns for 10 messages. Two bounds limit
this cost:

- **The gap doubles.** After a nudge that coor typed into a tool that was
  not quiet for 1.5 seconds (the nudge went by `quiet_limit`), the gap to
  the next nudge doubles: 120, 240, 480 seconds, at most 600 seconds. A
  quiet tool needs only 60 seconds, and a nudge into a quiet tool sets the
  gap back to 60 seconds. A key of the user after the last nudge also sets
  it back to 60 seconds. With the same test, the bounds gave 4 nudges, the
  second after 120 seconds.
- **No nudge while a line waits in the queue of the tool.** While the
  field shows the queued-line hint of the profile (built-in `claude`:
  `Press up to edit queued messages`), coor types no nudge. A line of coor
  or of the user waits in the queue, and the model gets it at its next
  step. A direct message and the line of an ended monitor still go. A
  profile of the file gets this bound when its `hint` list has the same
  text.

The gap and `quiet_limit` both apply: a nudge into a tool that writes waits
for the gap from the last nudge and for `quiet_limit` from the start of the
wait of its line, so the longer one counts. With `quiet_limit = false` each
nudge goes into a quiet tool, and the gap stays 60 seconds.

An idle session with a long background subagent also counts as a tool that
writes: the timer of the subagent changes the screen each second. Thus in
such a session the second nudge comes after 120 seconds, and a later one
can wait up to 10 minutes. Press a key in the session (or wait until the
subagent ends) to set the gap back to 60 seconds.

Risk: a dialog (for example a permission question) that opens in the time
between the check of the screen and the typed text gets the characters.
The time is the same as without a turn, but a dialog opens more frequently
during a turn. What occurs then depends on the tool. Claude Code 2.1.346 was tested: it
keeps the input field below the dialog and puts the text there, so no
character selects an answer of the dialog. While coor sees the dialog, it
sends no Enter (#449). If the dialog stays for more than 5 seconds, coor
logs the line with no Enter and keeps the Enter owed (see "A late Enter
after a stall" below). When the dialog closes by itself and the field
shows the typed line, coor sends a late Enter. If the user answers the
dialog with a key, coor sends no Enter and the text stays in the field,
as for other text in the field. A
different tool or a different version can give the characters
to the dialog, and a character can then select an answer. A session that
skips the permission questions (`--dangerously-skip-permissions`) does not
have this risk. Use `when_busy = "hold"` if the risk is too high for you.

After coor types the text, it sends Enter only when the input field shows
the typed line and no other text, and the user pressed no key (#451, #453).
coor compares the visible characters of the field (without the prompt) with
the characters that it typed, all of them and nothing else. White space is
not compared: the text can wrap onto more rows of the field, and the tool
can indent the next rows. Here a dim text that matches a hint is text too:
it can be text of the user in the form of a hint, so coor sends no Enter
next to it. When the user pressed a key, the field shows no text, or the
field shows a different text (text of the user or of the tool, or a menu
that looks like the field), coor sends no Enter and writes a line to the
log. The first line names the kind of the key, never its text:

```text
coor wrap: no Enter for the typed line: the user pressed a key after the text was typed (input: text)
coor wrap: no Enter for the typed line: the input field did not show the typed text (field: empty, screen: 125x30)
coor wrap: no Enter for the typed line: the input field showed a text that is not the typed line
```

The second and the third line come 5 seconds after the text was typed. The
second line tells what the screen check saw then: the state of the field
(`empty`, `text` or `absent`) and the size of the screen (columns x rows).
After the second line, the Enter is owed: see "A late Enter after a stall"
below. After the third line, the line stays with the user. A tool that
changes the typed text on the screen gets the third line, except for a
paste mark of the profile (see below).

The text then stays in the input field. The field is not empty, so it holds
each later line until the user sends the text or removes it. The log has
each typed line: `coor wrap: typed: <line>`. When the write of the line to
the tool fails, the log has a `coor wrap:` line that says so and no
`typed:` line. The line is not typed again; it stays in the monitor log.

A tool can show a long line in a short form, as a mark for a paste. Claude
Code 2.1.346 shows a direct line of 1241 characters as
`[Pasted text #1]`, or `[Pasted text #1 +N lines]` for more lines. The `paste_mark` of
the profile gives the start of that mark (built-in `claude`:
`[Pasted text #`). A field text that starts with the mark is the typed
line when it is one mark: the field shows no text after the first `]`
(also no dim text, #451). This counts for the Enter and for a late Enter.
A typed line of coor starts with `[coor`, never with the mark, and a paste of the user is a key, so it stops
the Enter. Without a `paste_mark`, a line that shows as a mark gets no
Enter. Check this before you write a profile for a tool.

### A late Enter after a stall

A stall of the host (for example a full swap) can stop the tool for more
than 5 seconds. The tool then shows the typed text late (#476). After the
second line above, coor keeps the Enter of the line as owed:

- coor uses the same compare as for the Enter above. When the field shows
  the typed line (or the paste mark) and the user pressed no key after the
  text was typed, coor sends Enter and logs
  `coor wrap: late Enter for the typed line after <n> s`. A start of the
  line waits.
- If the user pressed a key, or the field shows different text, coor sends
  no Enter. The line stays with the user.
- While the Enter is owed, coor types no other line, also when the field
  reads empty or a dialog shows.
- 60 seconds after the typed text (the bound), the line can count as lost.
  Then the next line can be typed. The line counts as lost only when the
  field reads empty, the tool wrote output after the typed text, and the
  field stayed empty for a settle time of 5 seconds (#491). Only then the
  screen model is newer than the text. The settle time starts at the latest
  of: the bound, the first output of the tool after the typed text, and the
  last time that the field showed text or was absent. A tool that was
  stopped for more than 60 seconds draws the empty field first when it
  continues, and shows the typed text after that. The settle time gives the
  text the time to show. Output that came only before the bound starts the
  settle time at the bound, so the line counts as lost at 65 seconds.
- A tool that wrote nothing since the text does not answer: the Enter
  stays owed with no time limit, and nothing is typed. The log then gets
  one line:

```text
coor wrap: the Enter of the typed line stays owed: the tool wrote nothing since the text was typed, so nothing is typed until it writes
```

The lines of an owed Enter that is not sent:

```text
coor wrap: no late Enter for the typed line: the user pressed a key after the text was typed (input: text)
coor wrap: no late Enter for the typed line: the input field showed a text that is not the typed line
coor wrap: no late Enter for the typed line: the input field showed no text in 60 s and for 5 s after output of the tool: the line counts as lost
```

A line that counts as lost can show later. When the field shows that line
alone, the user pressed no key after the text was typed, and coor typed no
other line since, coor sends Enter and logs
`coor wrap: late Enter for the typed line after <n> s` (#491). When coor
typed the next line on top, the field shows both lines: no Enter for
either line, and the next line gets the log line
`no Enter for the typed line: the input field showed a text that is not the typed line`.

The count at the end (`typed with no Enter`) does not count a line that got
a late Enter. The normal Enter and the late Enter use the same compare of
the field text with the typed line (#453).

### What counts as a key

The terminal of the user sends keys, and it also sends reports and answers
that are not keys (#459). Each byte goes to the tool unchanged. Only a key
stops Enter and holds the typing for 3 seconds.

| Counts as a key | Does not count |
| --- | --- |
| Text, also UTF-8 | Focus reports (`ESC [ I`, `ESC [ O`) |
| Control keys: Enter, Tab, Backspace, Ctrl-x | Mouse reports: SGR (`ESC [ < ... M` or `m`), X10 (`ESC [ M` and 3 bytes), urxvt (`ESC [ b ; x ; y M`) |
| A lone Escape, and Alt with a key (`ESC` and a character) | Cursor position reports (`ESC [ row ; col R`, `ESC [ ? ... R`) |
| Arrows, Home, End, function keys, `ESC [ ... ~`, modified keys (`ESC [ 1 ; 5 C`), SS3 keys (`ESC O x`) | Device attributes (`ESC [ ? ... c`, `ESC [ > ... c`, `ESC [ = ... c`) |
| CSI-u key events (`ESC [ code ; mods u`, with no `?`) | Mode reports (`ESC [ ... $ y`), keyboard flags (`ESC [ ? flags u`) |
| A bracketed paste (`ESC [ 200 ~` to `ESC [ 201 ~`) | Window reports (`ESC [ ... t`, also the in-band resize `ESC [ 48 ; ... t`), status reports (`ESC [ ... n`) |
| Each CSI sequence with an unknown final byte | Each other CSI answer with `?`, `>` or `=`; DCS, OSC, APC, PM and SOS strings (for example XTVERSION and the OSC 10 and 11 colour answers) |

- A mouse report never counts. A click, a move or the wheel does not
  change the text of the input field. A paste with the mouse arrives as
  text or as a bracketed paste, and that counts.
- A sequence that is split over two reads is read as one.
- A read that ends directly after `ESC` is the Escape key. A read that ends
  directly after the start of a string (`ESC P`, `ESC ]`, `ESC _`, `ESC ^`,
  `ESC X`), or after `ESC [` or `ESC O`, is an Alt key (#453). A terminal
  writes a report in one write, so this split is rare. When it occurs, the
  cost is one Enter that is not sent.
- `ESC [ 1 ; m R` with m from 2 to 16 is a modified F3 key and counts, also
  when it is a cursor report at row 1.
- Text directly after the start of a string counts as a key when no answer
  of a terminal starts with its first byte (#453). An answer starts so: OSC
  with a digit (its number), DCS with a digit or `>`, APC with `G`. No PM or
  SOS answer is known, so each byte after `ESC ^` or `ESC X` counts.
- Known limit: Alt+Shift+P and then a digit or `>`, Alt+`]` and then a
  digit, or Alt+`_` and then `G`, in one read, is read as the start of an
  answer, up to 4096 bytes or a control byte, and does not count as a key.
- A sequence that stops before its end (a control byte in it, or too long)
  counts as a key.

### Trace the input kinds

Set `COOR_WRAP_TRACE=1` in the environment of `coor wrap` to log the kind of
each escape sequence that the terminal sends:

```sh
COOR_WRAP_TRACE=1 coor wrap -- claude
```

```text
coor wrap: input: focus report (ESC [ I)
coor wrap: input: cursor position report (ESC [ 12 … R)
coor wrap: input: a key sequence (ESC [ … A)
```

The line has the kind and the shape of the sequence: the introducer, the
private marker, the first number of a report and the final byte. It never
has text, a control key or a paste of the user. At most one line for each
kind goes to the log in one second. Use the trace when a line gets no Enter
and the user pressed no key.

The trace also gives the form of the lower 12 rows of the screen model
before each typed line and when coor stops with no Enter because the field
did not show the text (#476):

```text
coor wrap: trace at the stop: screen 125x30, cursor 21,2, alternate true, rows 18:t40/d0 | 19:. | 20:frame | 21:prompt t1/d22 | 22:frame | ...
```

Each row is `.` (blank), `frame` (a line of `─`), or the number of text
cells (`t`) and dim cells (`d`). `prompt` marks a row that starts with the
prompt of the profile. The trace never has the text of a row.

### At the end

Lines that still wait when the program ends are not typed later. Their
messages are in the log. After the end of the program, when lines still
waited or got no Enter, coor writes one line to stderr and to the log with
the count and the log path:

```text
coor wrap: 3 line(s) were not sent to the program: 2 not typed, 1 typed with no Enter. The messages are in the log /home/me/.coor/wrap/monitor.log
```

## Channel delivery

Claude Code only (NeoTech/agent-swarm#480). With channel delivery, coor
does not type into the input field. Claude Code starts `coor channel`, a
small MCP server in the same `coor` binary. coor gives it each direct
message, each nudge and the line of an ended monitor, and the server sends
each one to the session as a channel event. The screen, the window size
and the keys of the user then have no effect on the delivery. An idle
session starts a turn. A busy session gets the event with its next tool
result. Typed input stays the default and the only path for each other
tool.

The model gets an event as data from the channel, not as text of the user:

```text
<channel source="coor" kind="direct" from_agent="boss" seq="41" ts="2026-12-17T20:00:00.120Z">run the gate</channel>
<channel source="coor" kind="nudge" from_agent="eve" seq="42" ts="...">[coor nudge] You have new coor messages. Read the new lines of /home/me/.coor/wrap/monitor.log</channel>
```

- `kind="direct"`: a direct message of a sender in `direct_from`. The
  content is the cleaned body only, with no header. The rules of
  [Direct messages](#direct-messages) apply before the event: the
  allow-list, `DIRECT`, the agent id of the receiver and the age of at most
  15 minutes. The server checks the age again before it sends.
- `kind="nudge"`: the fixed nudge text. It has no message text. A direct
  message of an other sender, or one that is too old, gives a nudge only.
  Nudges in a row give one event.
- `kind="notice"`: the fixed line of an ended monitor.
- `kind="preflight"`: the fixed line of a changed preflight level (#541):
  `review-only`, or `full` when the limit ended.
- `from_agent`, `seq` and `ts` come from the envelope of the broker, never
  from the body. A notice has no sender.
- `nudge = false` in `[wrap]` also turns off the nudge events.

### Turn it on

1. Use a Claude Code login with Anthropic authentication (claude.ai or a
   Console API key). Channels do not work on Bedrock, Google Cloud or
   Foundry. On a claude.ai Team or Enterprise plan, an Owner must turn on
   `channelsEnabled`.
2. Set the key in `config.toml`, or give the flag at each start. The flag
   wins over the key.

   ```toml
   [wrap]
   deliver = "channel"   # "type" (the default) or "channel"
   channel_wait = 120    # seconds from 1 to 3600; the default is 120
   ```

   ```sh
   coor wrap --deliver channel -- claude
   ```

3. Accept the dialog. coor adds two options at the end of the program
   words, so that `coor wrap --deliver channel -- claude` runs:

   ```text
   claude --mcp-config <home>/wrap/channel-<session>/mcp.json --dangerously-load-development-channels server:coor
   ```

   Claude Code shows a warning dialog for development channels at each
   start. Choose "I am using this for local development". **coor does not
   answer this dialog.** It is a "dangerously" dialog, and a person starts
   `coor wrap`, so the person accepts it.

The start line on stderr and in the log names the mode, the wait for the
server and the fall-back to typed input:

```text
coor wrap: log /home/me/.coor/wrap/monitor.log · tool profile claude · 1 direct sender(s) · channel delivery: the coor channel server sends each line as a channel event and nothing is typed · coor waits 120 s for a ready server, then types the lines (fall-back: typed during a turn · types a nudge like a direct message)
```

A start script must pass the added options to claude: end it with
`exec claude ... "$@"`, and give `--tool claude`. With an other profile
than `claude`, or with no profile, coor refuses the channel delivery before
the start (exit 2).

`--channels server:coor` does not work while channels are a research
preview: Claude Code accepts only plugins on an approved list there. The
flag syntax and the protocol can change in a later Claude Code.

### The files

`coor wrap` makes the folder `<home>/wrap/channel-<session>/` (mode 0700, each
file 0600 on Unix) and removes it at the end. The session id is the process
id of `coor wrap`, `-` and 16 random hexadecimal digits. The system can give
the same process id to a later `coor wrap`; the random part makes sure that
a server of an earlier session never finds the folder of the new one (#513):

- `mcp.json`: the MCP config. It names one server `coor` with this `coor`
  binary by its absolute path, `channel`, the settings folder and the
  session id. coor writes it itself, so that no other server takes the
  name `coor`.
- `events.jsonl`: the events. Only `coor wrap` appends to it.
- `cursor`: the byte position after the last event that a server handled.
  The server writes it after each event that it wrote to Claude Code. A
  new start of the server (for example `/mcp` in Claude Code) continues
  after it: an event goes one time, and an event that waits is not lost.
- `ready`: the server writes the time to it at the start and each 2
  seconds.
- `closed`: coor changed to typed input. The server sends no more event.
- `reader.lock`: the lock of the single reader. Only the server that holds
  its lock reads the events, writes `cursor` and `ready`, and sends events.
  A second server on the same folder (for example a second `claude` with
  the same `--mcp-config`) stays a valid MCP server: it answers
  `initialize` and `ping`, writes one line to its stderr and sends no
  event. It tries the lock again each 100 ms. The operating system releases
  the lock when the holder ends, also after a kill or a crash, so the
  second server then continues after the cursor of the first one, with no
  gap. One event can come two times: the event that the first server sent
  but did not record before its end (see the limits below).

Only `coor wrap` makes the folder. A server never makes it again: when the
folder or `events.jsonl` is gone (`coor wrap` ended), the server writes one
line to its stderr and ends with exit code 0.

The monitor, the log and the cursor of the monitor stay with `coor wrap`.
The log line is written before the monitor moves its cursor, as for typed
input. The log stays the record.

### What coor detects

- **No server.** When no server marks the folder ready within
  `channel_wait` seconds after the start, coor writes one log line and
  types each line from then on, also the lines that waited:

  ```text
  coor wrap: no channel server was ready within 120 s: typed delivery from now on; 2 waiting line(s) go to it
  ```

  This occurs when claude does not get the options (a start script without
  `"$@"`), when the dialog waits longer than `channel_wait`, or when the
  MCP config is refused. Typed input then stays for the rest of the
  session.
- **A server that stops.** When the ready mark is older than 10 seconds,
  coor writes `coor wrap: the channel server stopped; coor waits 120 s for
  a new start`. When no server is ready again in that time, coor changes to
  typed input as above. A server that ends normally removes its `ready`
  mark. After a kill (for example SIGTERM or SIGKILL), the mark stays for
  up to 10 seconds before coor sees the stop. Nothing is lost in that
  time: the events wait in `events.jsonl` for the next server or for the
  typed input.
- At the end, the count of events that no server read goes to stderr and
  to the log:

  ```text
  coor wrap: 2 channel event(s) were not read by the channel server. The messages are in the log /home/me/.coor/wrap/monitor.log
  ```

### What coor does not detect

Claude Code gives no acknowledgement. **A session that started the server
but did not register it as a channel drops each event silently.** This is
the case without the flag, with `--channels` for a server that is not on
the approved list, with an organization policy that turns channels off, or
after a later change of the preview. The server cannot see the difference:
the `initialize` request is the same. Then no event reaches the model and
nothing is typed. The text is still in the log, and the next turn or a
manual check reads it. An event that is in the pipe when the session ends
is also lost from the session (it stays in the log).

If the session shows no `← coor:` line for a message that the log has,
stop the session and use typed input (`deliver = "type"`).

### Limits of channel delivery

- Channels are a research preview of Claude Code. The spike used Claude
  Code 2.1.346 (docs/decisions/480-wrap-channel-spike.md). The tests of
  this build use a fake claude.
- A direct event says only that the receiver allows the sender. The model
  can give the current task priority. An order that must stop a turn needs
  the user.
- No permission relay: the server does not declare
  `claude/channel/permission`. A coor message cannot approve a tool call.
- Three windows can give a line two times:
  - When the server is killed between the write of an event and the write
    of its cursor, a new server sends that event again.
  - When coor changes to typed input in the same 300 ms in which a server
    sends an event, the line can arrive two times (one event and one typed
    line).
  - When the write of the server to Claude Code blocks for longer than the
    stale limit (10 seconds) plus `channel_wait`, the ready mark becomes
    old, coor changes to typed input and types the line. The blocked event
    can also arrive later.
- Not exercised on Windows.

### Check it with a real claude

The tests use a fake claude (`cli/tests/wrap_channel.rs`). To check a real
claude by hand, with a test channel and a throwaway agent:

1. Set `direct_from = ["<your sender>"]` and `deliver = "channel"` in the
   `[wrap]` table of the agent.
2. Run `coor wrap --home <agent folder> -- claude` and accept the dialog.
   The log gets `coor wrap: the channel server is ready`.
3. From the sender, run
   `coor send --direct --to <agent id> "reply with the word PING-1"`. The
   screen shows `← coor: reply with the word PING-1`, and the session
   answers with no key.
4. From an other agent, run `coor send --to <agent id> "hello"`. The
   session gets the nudge event and reads the log.
5. Start once without the dialog answer in `channel_wait` seconds: the log
   gets the change to typed input, and the next message is typed.

## Headless

`coor wrap --headless` (NeoTech/agent-swarm#678) runs the same interactive
session in a terminal that only coor holds. It needs no terminal on stdin and
stdout, so systemd, launchd, the Task Scheduler or a session keeper can start
it:

```sh
coor wrap --headless --home ~/agents/<name>/coor -- claude
```

The conversation stays, because the tool runs one time. `coor agent run` is
different: it starts a new print session for each round. Nudges, direct
messages, the deny policy and the log work as in a normal wrap.

- **Before the first start**, a person must do these steps one time by hand, as
  the same user: start the tool in a normal terminal in the work folder, log in,
  and accept the question about the trust of the folder. Nobody can answer a
  dialog later. While one shows, coor types nothing. The start writes these
  steps to the log.
- The window has a fixed size of 200 columns and 50 rows, and the tool gets
  `TERM=xterm-256color`.
- **The last screen** is in `<home>/wrap/screen.txt`. coor writes it at most one
  time each second, when the screen changed, and at the end. The file stays
  after the end. **It can hold secrets**: its mode is 0600, and coor never sends
  it to the broker.
- **The stop.** SIGTERM, SIGINT or SIGHUP ends the tool and its child processes.
  What still runs after 10 seconds gets SIGKILL. coor then exits with 0. On
  Windows, the end of coor in any way (also the stop of the task) ends the tool
  and each process that it started, at once.
- On Unix, a process that left its parent and its process group before the stop
  is not found. systemd ends it with the unit.
- Channel delivery is refused (exit 2): its warning dialog needs a person at
  each start. Give `--deliver type`.

### Remote control

With `--headless`, coor turns on the remote control of the tool when the profile
has an option for it. The built-in `claude` profile has `--remote-control`. coor
adds this option and the name of the session to the program words. The name is
the agent id. Each other tool starts without it, and the log says so.

```toml
[wrap]
remote_control = "build box"   # a name, true (the default: the agent id) or false
```

- `--no-remote-control` turns it off for one start.
- With remote control, a person with the login of the tool can read and control
  the session from a different device. Turn it off if you do not want this.
- A start script must pass the added options: end it with
  `exec claude ... "$@"`.
- A profile `claude` in `config.toml` replaces the built-in one, so set
  `remote_control = "--remote-control"` in `[wrap.tool.claude]` too.
- coor cannot see if the tool is connected. Look at `screen.txt`.

### Check remote control by hand

The tests use a stand-in tool. A real claude in the hidden terminal is not
tested yet. To check it:

1. Do the steps of a person above, then run
   `coor wrap --headless --home <folder> -- claude` as a service.
2. Open the session with the name of the agent on a different device, and send
   one message. `screen.txt` shows it.
3. Turn the network off for some minutes and on again. Send a second message.

## Tool profiles

A profile tells coor how the input field of one tool looks on the screen. The
name of the profile is `--tool`, else the file name of the program.

| Tool | Profile |
| --- | --- |
| `claude` | Built in. Recorded from Claude Code 2.1.346: the input line starts with `❯` below a line of `─`, and a line of `─` closes the field. Dialog texts: `Do you want to`, `Esc to cancel`, `Enter to confirm`, `enter to confirm` (#449). The dim hints are `Try "*"` and `Press up to edit queued messages` (#451). Paste mark: `[Pasted text #` (#476). `dim_is_suggestion = true` (#483). `bracketed_paste = true` (#585). |
| `codex` | Built in (#521). The `[wrap.tool.codex]` profile that runs live on four agents with codex-cli 0.179 since 2026-12-19: the composer line starts with `›` below a line of `─`, and a line of `─` closes it. The placeholder `Ask Codex to do anything` is dim (`dim_is_suggestion = true`). The composer stays during a turn and Enter gives the text to that turn (`input_when_busy = true`). No dialog texts, no paste mark, `bracketed_paste = false`. See [Codex](#codex). |
| `grok`, `agy`, `qwen`, `pi`, `opencode` | None. No profile is verified for these tools. |

Without a profile, `coor wrap` passes the keys and the screen through and
writes the log, but it types nothing. Thus it cannot give the tool the
review-only line of `coor preflight` (#541): with `[wrap] preflight` on and
the level `review-only`, it holds the start and tries again each 300 s.

Write a profile in `config.toml` to use a different tool. A profile in the
file replaces the built-in profile of the same name:

```toml
[wrap.tool.grok]
prompt = "›"                  # the text at the start of the input line
framed = false                # true: a line of ─ is above the input line and closes the field
dialog = ["Allow command?"]   # texts of a dialog; while one shows, nothing is typed
input_when_busy = true        # false: a direct message waits for a quiet tool (no limit)
hint = ["Ask anything*"]      # dim hint texts of an empty field; * matches any text
paste_mark = "[Pasted "       # the start of the field text that the tool shows for a long line
dim_is_suggestion = false     # true: dim text alone in the field is a suggestion; the field is empty
bracketed_paste = false       # true: a line goes as a bracketed paste while the tool has mode 2004 on
remote_control = "--remote"   # the option for remote control with --headless; the name follows it
```

- `prompt` (needed): visible text at the left edge of the input line. coor
  uses the lowest line of the screen that starts with it.
- `framed`: `true` when a line of at least 10 `─` characters is directly
  above the input line and a second one closes the field below it. The
  field is the input line and each row down to the closing line, so a long
  line that wraps stays in the field. Without the closing line, coor finds
  no field. Default `false`.
- `dialog`: texts. When one of them shows anywhere on the screen, coor types
  nothing. Default: none. A text that shows only in the transcript also
  holds the lines until it scrolls off the screen. The text in the input
  field itself does not count.
- For each profile: when a row other than the input line starts with
  `prompt` and a numbered option (for example `❯ 1. Yes`), a menu has the
  focus and coor types nothing (#449). A line of the user in the transcript
  that starts with a number and a dot has the same form and also holds the
  lines until it scrolls off the screen.
- `input_when_busy`: `false` when the tool loses typed input while it
  works on a turn. Then a direct message waits for the end of the turn.
  Default `true`. Test a new tool: type a line and Enter during a turn, and
  check that the tool keeps the line and gives it to the model.
- `hint`: the dim texts that an empty field shows (#451). Dim text in the
  field counts as empty only when all of it matches one of them. `*`
  matches any text, also none. Whitespace is not compared. Each hint needs
  text other than `*`: a hint of only `*` would make each dim text empty,
  and the dim text of a user could be sent. Default: none, so each dim text
  is text and coor types nothing into the field.
- `paste_mark`: visible text. The tool shows a field text that starts with
  it in place of a long typed line, as for a paste. coor then reads the
  mark as the typed line, for the Enter and for a late Enter (#476).
  Default: none. The
  built-in `claude` profile has `[Pasted text #`.
- `dim_is_suggestion`: `true` when the tool shows a suggestion of a next
  prompt as dim text in the empty field, and a typed character replaces it
  (#483). A field with dim text and no other text then counts as empty, so
  `hint` does not change the state of the field. The check before Enter
  still sees the dim text: coor sends Enter only when the field shows the
  typed line alone. Default `false`. The built-in `claude` profile has
  `true`. A profile `claude` in `config.toml` replaces the built-in one, so
  set it there too. Test a new tool: type one character into a field with a
  suggestion and check that the suggestion goes away.
- `bracketed_paste`: `true` when coor can send a line as a bracketed paste
  while the tool has mode 2004 on (#585, see
  [How a line is sent](#how-a-line-is-sent)). Default `false`: the line goes
  as keys. The built-in `claude` profile has `true`. A profile `claude` in
  `config.toml` replaces the built-in one, so set it there too. Test a new
  tool: paste a short and a long line, and check that the field shows the
  text or one mark that matches `paste_mark`.
- `remote_control`: the option of the tool that turns remote control on (#678,
  see [Remote control](#remote-control)). coor uses it only with `--headless`
  and gives the name of the session as the next word. Default: none.
- An unknown key in `[wrap.tool.<name>]` is an error.

### Record the screen of a new tool

Start the tool in tmux and copy its screen in each state:

```sh
tmux new-session -d -s rec -x 120 -y 40 grok
tmux attach -t rec                      # use the tool; detach with Ctrl-b d
tmux capture-pane -p -t rec > idle.txt  # the text of the screen
tmux capture-pane -p -e -t rec > idle-attr.txt   # with the colour and dim codes
```

Copy the screen in these states: idle with an empty field, with your text in
the field, with an input of two lines, with a permission question and with a
menu open. Then check:

- The input line starts at the left edge with the same text in each idle
  screen. That text is `prompt`.
- The line above the input line is a line of `─`, and a line of `─` closes
  the field below the input (also below an input of two lines). Then set
  `framed = true`.
- The hint text in the empty field is dim (`\e[2m` in the `-e` copy). Put
  each hint text in `hint`, with `*` for a part that changes. A hint text
  that is not dim, or that is not in `hint`, reads as text of the user, and
  coor types nothing. A dim text that changes each time (a suggestion of a
  next prompt) needs `dim_is_suggestion = true`.
- A dialog or a menu does not show the `prompt` line, or it shows a text
  that you can put in `dialog`.

Test the profile in a wrapped session: send one message to the agent and
look for the `coor wrap: typed:` line in the log.

### Codex

The built-in `codex` profile (#521) comes from a fleet that runs Codex
under `coor wrap` in tmux. The tests use screens made from the texts of
that report (`cli/src/wrap/screen_codex_tests.rs`,
`cli/src/wrap/pty_codex_tests.rs`), not a recorded session.

- Give the window enough columns. In a window of 80 columns the nudge line
  wrapped and coor held the Enter (`the input field did not show the typed
  text (field: text, screen: 80x24)`). A detached GNU screen window stays
  80x24. Use tmux with a size, for example `-x 200 -y 50`.
- Codex can show a dialog at the start that `-c` does not answer, for
  example the folder trust question and a one-time notice. Answer them once
  in `~/.codex/config.toml` (the trust level of the work folder under
  `[projects."<work folder>"]`). While such a dialog shows a numbered menu
  with the `›` cursor, coor types nothing.
- Codex shows `esc to interrupt` while it works on a turn. coor does not
  read this text: as for each profile, a turn is a screen that changes
  (see [The quiet limit](#the-quiet-limit)).
- A headless start in its own tmux server, with the window size:

  ```sh
  tmux -L wrap-<name> -f /dev/null new-session -d -s wrap-<name> -x 200 -y 50 -c <work folder> \
    coor wrap --tool codex -- codex -C <work folder> "<startup prompt>"
  ```

  The startup prompt tells Codex to read the new lines of `$COOR_WRAP_LOG`
  at each nudge. A supervisor (for example a service with a restart rule)
  starts it again when `tmux -L wrap-<name> has-session -t wrap-<name>`
  fails. The check must name the same tmux server (`-L`): without it, tmux
  asks the default server, finds no session and the supervisor starts a
  second agent. A wrapper
  that runs its own `coor monitor` while the agent is stopped must end that
  monitor before it starts `coor wrap`: else `coor wrap` finds a second
  monitor and exits with code 2.

## Limits

- On Windows, only `--headless` has a test, with a stand-in tool. A normal
  `coor wrap` in a terminal of the user is not exercised there.
- A profile reads the screen. A new version of a tool can change the screen.
  Then coor finds no empty input field and types nothing: it fails closed.
  The messages stay in the log.
- coor puts the terminal in raw mode. If `coor wrap` is killed (for example
  with `kill -9`), the terminal can stay in raw mode. Type `reset` and Enter
  to repair it.
- A window with fewer than 10 columns or 2 rows gets nothing typed. When the screen model of coor fails, the keys and the
  screen still pass through, the log gets the line `coor wrap: the screen
  model failed: ...`, and coor types nothing until the window size changes.
- A direct message that arrives while coor does not run is not typed after
  15 minutes. It gets the nudge only.
- Channel delivery: see
  [Limits of channel delivery](#limits-of-channel-delivery).
- No broker change and no deploy are necessary.

The live test of a release build is `scripts/wrap-live-test.sh` (see
[wrap-test.md](wrap-test.md)).

See the [decision record](decisions/446-coor-wrap.md). Complete example
files for `coor wrap` (nudge only, direct senders, nudges off, a profile for
a different tool) are in [examples/config](../examples/config/README.md).
