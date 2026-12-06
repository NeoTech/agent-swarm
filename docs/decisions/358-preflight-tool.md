# 358: preflight reads the usage of its own tool

Cause: a session that ran `coor preflight` without `--tool` and without an
environment marker got the default `claude`. The agent loop passes `--tool`,
but a session of grok did not. The Claude source was the host default
`claude -p /usage`.

Chosen: without `--tool`, read `TOOL` from the `agent.env` next to the `coor`
home folder. The usage WAIT names the tool and the file name of the program of the usage
command. It holds no argument: an argument can hold a secret or a path, and a
long one pushes the limit past the 200-character cut of the reason. A tool
mismatch names its origin (`--tool` or `agent.env TOOL=`). The default
`claude` stays for a host with no agent.env (#286).

Dropped: a fail-closed WAIT for an unknown tool (it breaks a plain claude
host); a new environment marker for grok (none is known); the full usage command in the
WAIT (it can leak an argument off the host).
