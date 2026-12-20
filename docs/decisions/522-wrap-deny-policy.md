# 522: one deny policy for each wrapped tool

Issue: NeoTech/agent-swarm#522. Documentation:
[docs/wrap.md](../wrap.md#deny-policy), [docs/doctor.md](../doctor.md),
[docs/protocol.md](../protocol.md) section 16.

The security review of the issue (item 5) is done. Its findings are the
issues #523, #524 and #525. This record is for items 1 to 4.

## Decisions

1. **The policy is in `[wrap.deny]` of `config.toml`.** It is a list of
   command prefixes: each tool with rules can express a prefix. Dropped: a
   policy that the broker sends. A message or a broker value must not change
   the rules of an agent ([threat model](19-threat-model.md)).
2. **The baseline has names.** `allow = ["curl"]` removes one entry, and the
   others stay. An unknown name is an error. Dropped: to remove an entry by
   its command text, because a small difference in the text would do nothing
   and give no message.
3. **A tool with no known rule format does not start.** The operator can name
   it in `unguarded`. This stops `coor wrap -- grok` after the update until
   the operator adds one line. Dropped: a warning only. The issue asks for a
   refusal, and nobody reads a warning in a background pane.
4. **Codex gets one file for each settings folder**, and the name has a hash
   of the folder path. Codex applies each file of the `rules` folder, and the
   strictest decision wins. Two agents on one `CODEX_HOME` thus never remove
   a rule of each other. Dropped: one shared file (the last start wins), and
   a private `CODEX_HOME` that coor makes (it has the login of the user).
5. **Codex checks the file before it is in place.** coor writes a draft with
   a different file ending, runs `codex execpolicy check` on the first
   command, asks for the decision `forbidden`, and then renames the draft.
   Codex checks the syntax of the full file, and the decision of one command.
6. **Claude Code gets `--disallowedTools`.** There is no check command, so
   coor refuses the one form that it can see to fail: a bare `--` in the
   program words. Dropped: a write to the settings files of Claude Code. They
   belong to the user, and other sessions read them.
7. **Words have a small set of characters.** No quote, bracket, comma or star
   can be in a command, so no text can end its rule in either format.
8. **The version is a hash of the rules**, not a number that a person sets.
   Two agents with the same version have the same rules.
9. **The version has its own header.** An older broker gives null for a
   client kind with an unknown form, so a longer `X-Coor-Client-Kind` would
   hide the kind after a CLI update. An older broker ignores an unknown
   header.
10. **`coor doctor --github` is an option.** `coor doctor` runs on hosts with
    no `gh` and no login, and its output is read by programs. The check warns
    and keeps exit code 0, as each other warning of `coor doctor`. Dropped:
    a check in each run, and a check at each `coor wrap` start (a request to
    GitHub and a new way to fail a start).
11. **The wildcard rules are for Claude Code only.** Codex has prefixes only.
    The documents name this difference.

## Not verified

- No real `codex` and no real `claude` ran with these rules. The tests use
  fake programs. The form of `--disallowedTools` agrees with `claude --help`.
  The Codex form was not checked against a real `codex`. If it is wrong,
  the check of decision 5 fails and codex does not start.
- Not exercised on Windows.
