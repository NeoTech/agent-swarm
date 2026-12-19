# Check a coor installation

Run `coor doctor` with the same settings as `coor send`. The command
checks the settings, then reads the credentials file. On Unix it checks
that the file mode gives no access to group or other users. On Windows,
it checks the file access control list.

The command checks the public health route and compares its protocol
number with the local protocol number. It then asks the channel for the
role of the agent token. Use a live channel token in `credentials`.
The command sends no message and takes no lease.

If the identity answer names the agent of the token, and the `agent_id`
in the settings is a different agent, `coor doctor` writes a warning to
stderr that names both agents. The broker uses the agent of the token, so
the `agent_id` setting does not change who the broker sees. A broker that
does not send the agent skips this check.

Use one token for each running process. Two processes on one token are
one agent to the broker. The second process's `queue next` returns the
active lease of the first process. Issue one token for each process, with
a different agent ID for each.

On success the command prints five lines to standard output.

```text
settings=ok
credentials=ok
broker=ok
protocol=1
role=worker
```

| Exit code | Meaning |
| --- | --- |
| 0 | All checks passed, or the command showed help. |
| 1 | The broker did not answer as expected, the protocol differs, the broker refused the token, or output failed. |
| 2 | The command line, settings or credentials are invalid. |

On failure, the command stops at the first failed check. It gives a
diagnostic on standard error for check failures. A broker built before
the identity route can pass the protocol check and return HTTP 404 for
the role check. Update the broker if that occurs.

If the broker build version differs from the CLI version, `coor doctor`
writes a warning to stderr. The protocol check still determines compatibility.

## Check the limits at GitHub

Run `coor doctor --github` in the environment of the agent, with the GitHub
login of the agent (NeoTech/agent-swarm#522). The deny policy of `coor wrap`
is a guard rail. The real limits are at GitHub: the branch rules and the
rights of the login. After the other checks, the command reads the repository
of the channel with `gh api` (or the program in `COOR_GH`) and prints two more
lines:

| Line | Meaning |
| --- | --- |
| `github_push=no` | The login has no write access. It cannot push or merge. |
| `github_push=pull-request` | A branch rule asks for a pull request or limits updates of the default branch. |
| `github_push=protected` | The default branch has the classic protection. Only an admin can read what it refuses, so check it by hand. |
| `github_push=yes` | The login can push directly to the default branch. |
| `github_merge=no` or `yes` | The login can merge pull requests when the branch rules allow it. |

A login that can push directly, can merge or is an admin of the repository
also gives a warning on stderr. The exit code stays 0. When `gh` fails or is
not logged in, the exit code is 1: the command never prints a pass for a
check that did not run.

Limits of this check:

- GitHub reports the rights of the account. A fine-grained token can have
  fewer rights than its account, so the check can warn too much.
- The check does not read the bypass list of a branch rule. An account on
  that list can push although the line is `pull-request`.
- The check reads the default branch only.

Without `--github`, the command makes no request to GitHub.

## Repair access on Windows

Run `coor doctor --fix-permissions` to give only the file owner access
to the existing `credentials`, `credentials-admin`, and
`cloudflare.json` files. The command disables inheritance on these
files, skips missing files, and prints the number of files it repaired.
It uses the selected settings folder and makes no broker request.
See [Windows credential files](admin-guide.md#windows-credential-files).
