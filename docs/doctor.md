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

## Repair access on Windows

Run `coor doctor --fix-permissions` to give only the file owner access
to the existing `credentials`, `credentials-admin`, and
`cloudflare.json` files. The command disables inheritance on these
files, skips missing files, and prints the number of files it repaired.
It uses the selected settings folder and makes no broker request.
See [Windows credential files](admin-guide.md#windows-credential-files).
