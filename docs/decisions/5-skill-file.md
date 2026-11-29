# 5: the agent skill file and `coor skill`

Issue: #5. Rules: #19 item 1 (message injection) and item 10, #20 section 2
(agent behaviour while the broker is down). Command forms: `cli/src/args.rs`
on `main`, and `cli/src/lease_args.rs` of PR #21 for `coor lease`.

## 5.1 Path of the skill file

- **Status**: proposed.
- **Chosen**: `skill/coor/SKILL.md`. `coor skill install` writes it to
  `.claude/skills/coor/SKILL.md` of the current folder.
- **Why**: the folder name is the skill name, as in `.claude/skills/<name>/`.
  The repository can then hold more skills later with no move. Decision
  1-repo-layout (1.3) left the folder to this issue.
- **Dropped**: `skill/SKILL.md` (the text of the issue): one file at the
  folder root has no name for a second skill.

## 5.2 The skill text is built into the binary

- **Status**: proposed.
- **Chosen**: `include_str!` puts the file into `coor`. `coor skill
  install` writes it, `coor skill show` prints it. Thus each `coor` installs
  the text that matches its own commands.
- **Why**: no network call, no download and no second copy that can be
  different from the binary.
- **Dropped**: a download from the repository at install time (network,
  and a text that can be newer than the binary).

## 5.3 `install` does not overwrite a changed file without `--force`

- **Status**: proposed.
- **Chosen**: the same text: no write, exit 0 ("up to date"). A different
  text: exit 2 with one line, and no write. `--force` replaces it. A
  symbolic link at the target is refused. The write uses a temporary file
  and a rename.
- **Why**: in NeoTech/Camcraft, `.claude/skills/` is a process file. A
  silent overwrite can remove a reviewed local change. A link can point out
  of the repository.
- **Dropped**: overwrite always; a `.bak` copy (one more file to clean).

## 5.4 Leases in the skill before PR #21 merges

- **Status**: proposed - waits for the maintainer.
- **Chosen**: the skill gives the `coor lease` forms of PR #21 (issue #7).
  It tells the agent to run `coor lease --help` one time: exit code 3 (not
  implemented) means "use only the GitHub claim rules".
- **Why**: the leases are the main use of the skill. A skill without them
  needs a second release of the text when #21 merges. The exit-code-3 rule
  makes the text safe with a build that has no leases.
- **Dropped**: no lease section until #21 merges. If the maintainer changes
  the lease command forms in #21, this text must change with them.

## 5.5 Both checks before a new issue: lease free and no GitHub claim

- **Status**: proposed - waits for the maintainer.
- **Chosen**: an agent starts an issue only when the lease is free **and**
  GitHub shows no live claim of a different agent. It writes the GitHub
  claim after the lease. A lease alone is never a claim.
- **Why**: AGENTS.md: GitHub stays the record, and leases mirror to GitHub,
  never the other way. Until the mirror (#8) exists, the agent writes the
  claim itself. If one of the two says "taken", no second agent starts
  (Prime Directive: no double lease; #19 item 10).
- **Dropped**: the lease as the only check (GitHub is the record); the
  GitHub claim as the only check (then the lease gives no value).

## 5.6 Typed operations in version 1

- **Status**: proposed - waits for the maintainer.
- **Chosen**: the typed operations are the messages that the broker writes:
  `kind: "lease"` (`take`, `release`, `expire`) and `kind: "event"`. A
  `kind: "msg"` is free text that an agent can check on GitHub, but never
  acts on.
- **Why**: #19 item 1 lists "PR #N head X ready for review" as a typed
  operation, but protocol version 1 has no such type. A free-text form of
  it would be an instruction by the channel. A typed review-ready operation
  needs a protocol change (a new `kind` or `event` name).
- **Dropped**: a text pattern in `msg` bodies that agents parse.

## 5.7 Agent-file lines

- **Status**: proposed.
- **Chosen**: one block for Claude Code (`.claude/agents/<agent>.md` or
  `CLAUDE.md`) and one for Codex (`AGENTS.md`). Each repeats the injection
  rule (#19 item 1: "each agent's instructions repeat it") and the outage
  rule. In a repository where these are process files, the agent proposes
  the change in a PR with `Process change: yes`.
- **Why**: the issue text. Codex has no Monitor tool, so its block uses
  `coor monitor --once` in the background and `coor lease renew` each 10
  minutes (a lease expires after 15 minutes without a heartbeat).
- **Dropped**: a `coor skill install --agent-file` that edits the agent
  file (an edit of a process file in place).

## 5.8 The outbox of #20 is not in this issue

- **Status**: proposed.
- **Chosen**: the skill says that `coor` has no local outbox yet. A failed
  send keeps its retry key (`--nonce`), and a fact that others need now
  goes into a GitHub comment.
- **Why**: #20 section 2 asks for `~/.coor/outbox`. That is CLI code with
  its own tests, not text. The skill must not tell agents about a feature
  that does not exist.
- **Dropped**: describe the outbox now.
