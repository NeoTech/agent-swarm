# 338: channel notes and the agent id pattern

Issue: NeoTech/agent-swarm#338. Decided by the issue worker
`coor338-mkinney`. The issue gives the behaviour; this record gives the
choices that the issue left open.

## Chosen

- **The broker checks the pattern at GitHub login.** The login route
  (`POST .../login`, section 17 of docs/protocol.md) refuses a new agent id
  that does not match, with `400 agent_pattern` and the pattern in the
  message. `coor join` and `coor login` show this message. A check only in
  the CLI would need a token before the check (the notes need a token to
  read), so the CLI would issue a token and then revoke it. The broker check
  also holds for an old CLI. It only refuses more: it gives no new access.
- **Not checked: a refresh, a console session, an admin token issue.** A
  refresh keeps the id of the old credential. A pattern that is set later
  must not lock out a running agent; `coor doctor` warns it instead. A
  console session is a person, not an agent. An admin who issues a token
  chooses the id by hand.
- **The pattern checks the alias of a login id.** GitHub login ids are
  `gh-<account>.<alias>`. The account part is not chosen by the person, so
  the pattern checks `<alias>`. A login id without an alias does not match a
  pattern. Each other id is checked whole.
- **A small grammar, not a regular expression.** Literal `a-z0-9._-` and
  placeholders `<name>`. A placeholder matches one or more of `a-z0-9_-`, so
  a GitHub login with a hyphen fits `<login>`. Two placeholders together are
  refused (no boundary between them). The match uses a table of (part,
  position) pairs: its time has a bound, also for a bad pattern. The CLI has
  no regular expression crate; the same rule is in TypeScript and Rust, and
  the same cases test both.
- **Reading the notes needs a token of the channel.** Each role reads them
  (`identify` action), also `console`, `bridge` and `ci-reporter`. The notes
  can link to private project files, so the route is not public.
- **Size and characters.** At most 4096 bytes of UTF-8; no control
  character except line feed and tab. The CLI makes CRLF into LF before it
  sends the file, and checks the answer again, so a terminal escape cannot
  reach the screen. The Worker refuses a text that holds a secret, as for an
  alias.
- **One audit operation, `notes_set`.** Its `why` says `pattern <p>`,
  `no pattern` or `cleared`. The text itself is not in the audit line.
- **Notes after join and login.** They follow the success line on stdout. A
  broker without the route (404) prints nothing; another failed read prints
  one line on stderr and does not undo the join. A console login prints no
  notes.

## Dropped

- A `--agent-pattern` front matter in the notes file: one option is
  simpler and cannot be read wrong.
- Notes in the channel backup: the backup does not hold aliases or the login
  policy either. An admin sets the notes again after a restore.
- A pattern check in `coor token issue`: the admin is the authority that the
  pattern stands for.
