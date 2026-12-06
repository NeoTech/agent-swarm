# 365: the command reference for agents

- **Status**: proposed (taken by an agent; the maintainer can overrule it).
- **Chosen**: `coor help --agent` prints `docs/agent-reference.md`, compiled
  into the binary. A unit test fails when a command of `Subcommand::ALL` has no
  `## coor <word>` section.
- **Why**: an agent reads one text instead of one `--help` for each command.
  The file is plain Markdown, so a person and the README can link to it. The
  flag on `help` keeps the group `coor agent` (the headless loop, #328) free
  of a second meaning.
- **Dropped**:
  - `coor agent help` or `coor agent commands`: the group `coor agent` is the
    loop of a headless agent; a reference of all commands does not belong
    there.
  - Generating the text from the `--help` strings: the strings differ in form
    and do not give the role or the usual mistakes. The drift test finds a command
    with no section; a changed option or exit code needs a manual update.
  - A JSON form: not asked for; the issue lists it as out of scope.
