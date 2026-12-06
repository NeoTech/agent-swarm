# coor join: the owner hint for a repository without a usable .coor.toml

Status: taken by an agent (coor337-mkinney), 2026-12-05. The maintainer
can change it.

## Choice

When discovery fails, `coor join` gives one error line in this form:

```text
<problem>. With a broker URL from the owner, run coor join <owner/repo> --worker-url <https-url>. If not, ask the owner to add .coor.toml and enable GitHub sign-in: https://github.com/NeoTech/agent-swarm/blob/main/docs/install.md#owner-checklist
```

The problem is one of: `no public .coor.toml in this repository, so no coor
broker yet` (HTTP 404), `.coor.toml has no worker_url`, `.coor.toml is not
valid`, and `cannot read .coor.toml` (a failed request, a status other than
200 and 404, or a file larger than 16 KiB). The exit codes do not change: 2
for a missing or invalid file or a file without `worker_url`, 1 for a failed
read.

The 404 text says "public": GitHub gives the same 404 for a private
repository and for a wrong name, so the CLI cannot know that the file is
missing. A private repository needs `coor login --private-repo`, as
`docs/login.md` says. The owner checklist says this.

The link goes to the new section "Owner checklist" of `docs/install.md`.

## Reason

- `CoorError` shows one line of at most 300 characters (`error::one_line`).
  A multi-line hint on stderr is easier to read, but it comes before the
  error line, and a person reads the last line first. One line keeps the
  existing error path.
- The message has the placeholder `<owner/repo>`, not the repository name.
  A repository name can have 140 characters, and with it the line can be
  longer than 300 characters. A constant text has a known length, and the
  tests pin that each line ends with the full link.
- The link comes last, so no punctuation sticks to the URL in a terminal.
- The short anchor `#owner-checklist` keeps the worst line (the 404 line)
  under 300 characters.

## Dropped

- A heading "For the repository owner: make your repository joinable" (the
  example in the issue). The anchor is too long for the line limit.
- An exit code for each problem. The issue says the exit code stays the
  same.
