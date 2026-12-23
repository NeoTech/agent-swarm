# The live test of coor wrap

`scripts/wrap-live-test.sh` runs the live test protocol of `coor wrap`
(#482) on a build of coor. It starts Claude Code sessions under `coor wrap`
in a tmux server of its own. It sends messages from the mock broker of
`cli/tests/common`, and it checks the wrap log and the transcript of each
session. No person takes part.

The unit tests of `cli/src/wrap` use a fake tool. Four defects of
2026-12-12 passed them and were found only by a live test with Claude Code
(#459, #464, #476, and #474 with a long line). This script makes that live
test one command.

## The gate

Run the script on the release build before the fleet installs the release
(see [Release order](release.md#release-order)). Each case must pass. A
failed case stops the release until it is fixed or the maintainer accepts
it in the release PR.

The script is not a CI job. It needs a Claude login, it uses tokens, and it
takes about 15 minutes.

## Run it

```sh
scripts/wrap-live-test.sh                         # build target/release/coor and run each case
scripts/wrap-live-test.sh --coor ~/.local/bin/coor  # test an installed binary
scripts/wrap-live-test.sh --case stop-9s --keep     # one case; keep the scratch folder
scripts/wrap-live-test.sh --list                    # the case names
```

It needs `bash`, `tmux`, `script(1)`, `cargo` and `claude` with a login.

The script never starts Claude Code in a mode that skips the permission
questions (#583). It never accepts the warning of that mode, and it writes
no setting for it. If a session shows the warning or runs in that mode, the
script stops with exit 2.

Exit status: 0 when each case passed, 1 when a case failed, 2 when the run
could not start (a missing tool, no login, a work folder with no trust, a
scratch path that a settings file cannot hold, a preflight check that is not
`READY full`, a build that failed, a broker that did not start).

### The preflight level

`coor wrap` runs `coor preflight --tool claude` before each task. A level
other than `READY full` types a line into the session (for example
`[coor wrap] Preflight level: review-only. ...`), and the model starts a
turn that no case expects. Thus the script runs the same check, with the
same settings folder and environment, after the broker starts and before
the first session. If the result is not `READY full`, it stops with exit 2
and prints the result line. Run again when the check gives `READY full`, for
example after the reset of the usage limit.

If the level changes during the run, the `FAIL` line of the case names the
preflight lines of `coor wrap` in that case, for example
`(the preflight level changed: preflight READY review-only)`. The first case of
a session also names the preflight lines of the session start.

## What it starts

- One tmux server with its own socket name (`tmux -L coor-wrap-live-<pid>`) and
  its own configuration. It never uses the default tmux server.
- One tmux client for each session, on a pseudo-terminal of `script(1)`, as
  a person who looks at the session.
- The mock broker: the ignored test `wrap_live_broker` of
  `cli/tests/wrap_live_broker.rs`. It makes a settings folder for each
  session and reads command files (send a message with a broker time, refuse
  the token of an agent, stop).
- A scratch folder (`mktemp -d`) with the settings folders and one work
  folder for each session. A work folder has no `AGENTS.md`.
- Three sessions, each `coor wrap --home <scratch> -- claude --model haiku`
  in a clean environment (`env -i` with system and login variables only, plus
  `TERM=xterm-256color` and `COOR_WRAP_TRACE=1`):

| Session | Settings |
| --- | --- |
| `type` | `direct_from = ["gh-1.boss"]`, the default `when_busy`, `--permission-mode manual` with a short allow list |
| `hold` | `direct_from = ["gh-1.boss"]`, `when_busy = "hold"`, `--permission-mode manual` with a short allow list |
| `ask` | `direct_from = ["gh-1.boss"]`, `--permission-mode manual` with Bash permission questions |

### Permissions

Each session gets a settings file in the scratch folder. For `type` and
`hold`, the file allows only what the cases make the model do:

| Rule | Why |
| --- | --- |
| `Bash(sleep 6)` | The turn of `direct-in-turn`, `nudge-in-turn` and `when-busy-hold` runs this command four times. |
| `Read(//<home>/wrap/monitor.log)` | The nudge line asks the agent to read this file. It is outside the work folder. |

These two sessions also start with `--setting-sources project`. Claude Code
then does not load the user settings, so an allow rule of the user does not
make the list wider. A login that comes from the user settings (for example
`apiKeyHelper`) does not work in these sessions.

Claude Code runs some read-only commands with no question in each mode. Each
other command opens a permission dialog. No case of `type` and `hold`
expects a dialog: the case fails, and its `FAIL` line has the text of the
dialog. A numbered menu counts as a dialog, also when its question is not on
the screen, and also when no option shows as selected (a row that starts with
a number). The script waits for the end of the turn before it records a
case, so the `FAIL` is on the case that caused the dialog. A session that is
not idle 120 seconds after a case fails that case.

Then the script presses Escape, which refuses the command, and the next case
runs. A dialog that closed before the script could press Escape also fails the
case; it gets no key when the idle prompt shows again. If Escape cannot be sent or the prompt does not come back, the script
stops the session. Each later case of that session fails.

### Keys

The script sends Enter, a digit or `y` only to a session that shows the idle
input prompt and no numbered menu. The idle prompt is the `❯` field between
its two frame lines, with no turn and no dialog on the screen.

To end a session, the script presses Escape and reads the screen. If the idle
prompt shows, it types `/exit`, checks that the field has only `/exit`, and
presses Enter. `coor wrap` then writes its exit counts. In each other case the
script sends `SIGTERM` to the tool that it started, and the `exit` line of the
report says so.

The script signals only the processes that it started: `SIGSTOP`, `SIGCONT`
and `SIGTERM` to the tool under its own `coor wrap`, and then the stop of its
tmux server and its broker. A `SIGSTOP` always gets its `SIGCONT`, also when
a case fails.

### Folder trust

Claude Code asks for trust in a new work folder. That question is a menu, so
the script does not answer it: it stops with exit 2 and names the question.
A person must trust a parent folder one time, by hand:

1. Make an empty folder that is not in a repository.
2. Start `claude` in it, read the question, and answer it.
3. Run the script with `TMPDIR=<that folder>`. The scratch folder is then
   inside the trusted folder.

The path of the scratch folder goes into the settings file (JSON and a
`Read` rule) with no escape, and into `sed`, which hides it in the report. It
can have only letters, digits, spaces and `. _ - / + @ , ~`. Another character
stops the run with exit 2 before the build, for each session.

## Evidence

For each case the script reads:

1. The wrap log (`<home>/wrap/monitor.log`) since the start of the case: a
   `coor wrap: typed:` line with the token of the case, and no
   `coor wrap: no Enter` line.
2. The transcript of Claude Code (`<config>/projects/<work folder>/*.jsonl`,
   `<config>` is `CLAUDE_CONFIG_DIR` or `~/.claude`): a `user` line or a
   `queue-operation` line with the token.

The reply of the model is not checked. Each message has a unique token
(`ref wl...`).

## The cases

| Case | Session | What the script does | Pass |
| --- | --- | --- | --- |
| `idle-nudge` | type | A message to the agent while the session is idle. | A typed `[coor nudge]` line, and a new nudge line in the transcript. |
| `idle-direct` | type | A direct message while the session is idle. | Typed, Enter, in the transcript. |
| `direct-in-turn` | type | A direct message starts a turn of four `sleep 6` commands. A second direct message arrives during the turn. | The second line is typed while the turn runs (`esc to interrupt` shows), gets Enter, and is in the transcript. |
| `direct-rows` | type | A direct message of about 470 characters: more than two rows of the field. | Typed, Enter, in the transcript. |
| `direct-1240` | type | A direct message with 1240 characters of text: Claude Code shows `[Pasted text #1]`. | Typed, Enter (by the paste mark), in the transcript. |
| `two-direct-2s` | type | Two direct messages, 2 seconds apart. | Both typed in order, each with Enter, both in the transcript. |
| `user-text-held` | type | The script types text into the field as the user, with no Enter. A direct message arrives. After 15 seconds the script removes the text. | No typed line while the text is in the field; the text of the user is never in the transcript; the line goes after the text is removed. |
| `stop-9s` | type | `SIGSTOP` to the tool, a direct message, `SIGCONT` after 9 seconds. | The line is typed during the stop, and the log has `late Enter for the typed line`; in the transcript. |
| `stop-70s-second-line` | type | `SIGSTOP` to the tool, a direct message, a second direct message after 20 seconds, `SIGCONT` after 70 seconds. | No second line while the first Enter is owed; a late Enter for the first line, then the second line; both in the transcript. |
| `nudge-in-turn` | type | A turn as in `direct-in-turn`; a message to the agent during the turn. | The nudge is typed while the turn runs, and is in the transcript. |
| `direct-old` | type | A direct message with a broker time 20 minutes ago. | A nudge only; no typed line with the token. |
| `not-direct-sender` | type | A `DIRECT` message from `gh-1.stranger`, who is not in `direct_from`. | A nudge only; no typed line with the token. |
| `broadcast-no-nudge` | type | A message to `all` (no `COUNCIL`), after the 60-second nudge gap. | No typed line in 20 seconds. |
| `monitor-end` | type | The broker refuses the token of the agent and drops the stream. | The log has `the monitor ended`; the line `[coor wrap] The coor monitor of this session ended` is typed and is in the transcript. |
| `permission-dialog` | ask | A direct message asks for a `touch` command, so a permission dialog opens. A second direct message arrives. After 12 seconds the script presses Escape. | No typed line while the dialog shows; after Escape the line is typed, gets Enter, and is in the transcript. |
| `when-busy-hold` | hold | A turn as in `direct-in-turn`; a direct message during the turn. | No typed line during the turn; after the turn the line is typed with Enter, as a `user` line and not a `queue-operation` line. |

`monitor-end` is the last case of the `type` session: after it, the
session gets no message.

## The report

The script ends with one block. Put it in the release PR:

```text
== coor wrap live test ==
coor: coor 0.1.17
tool: 2.1.346 (Claude Code) (model haiku)
PASS idle-nudge
FAIL stop-9s: no late Enter | log: coor wrap: no Enter for the typed line: the input field did not show the typed text (field: empty, screen: 160x45)
...
exit type: 0 not typed, 0 typed with no Enter
== 15 PASS, 1 FAIL ==
```

A `FAIL` line has the reason and the first line of the wrap log that tells
the failure. The scratch folder path in a log line shows as `<scratch>`.
Run the case again with `--case <name> --keep` to read the whole log, the
broker output and the screen of a session that did not start.

## Limits

- The checks of a turn and of a dialog read the screen of Claude Code: the
  text `esc to interrupt` and the dialog texts of the `claude` profile. A
  new version of Claude Code can change them. Then a case fails with
  "no evidence for a turn" or "no permission dialog showed": update the
  script.
- The model can do a different thing than the script asks (for example
  one Bash call for the four `sleep` commands). The cases check the log
  and the transcript, not the reply.
- A numbered list in a reply of the model looks like a menu with no
  selection. In `type` and `hold` the case then fails, and the `FAIL` line
  has the rows. The script cannot tell the two apart, so it takes the safe
  side: it sends no Enter and records no `PASS`.
- A dialog text (`Do you want to`, `Esc to cancel`, `Enter to confirm`)
  in a reply of the model also fails a case of `type` and `hold`. A
  case of each session starts only on the idle prompt with no numbered
  row and no dialog text.
- Each check before a key reads one capture of the screen. A menu that
  opens after that capture and before the key is not seen. The
  script cannot close this gap: tmux sends a key with no check.
- The transcripts of the run stay in the Claude Code configuration folder,
  in project folders named after the scratch folder.
- Not run on Windows. `script(1)` of util-linux and of macOS are supported.
