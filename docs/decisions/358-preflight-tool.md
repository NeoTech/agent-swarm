# 358: preflight reads the usage of its own tool

Cause: a session that ran `coor preflight` without `--tool` and without an
environment marker got the default `claude`. The agent loop passes `--tool`,
but a session of grok did not. The Claude source was the host default
`claude -p /usage`.

Chosen: without `--tool`, read `TOOL` from the `agent.env` next to the `coor`
home folder. The usage WAIT names the tool and the command. The default
`claude` stays for a host with no agent.env (#286).

Dropped: a fail-closed WAIT for an unknown tool (it breaks a plain claude
host); a new environment marker for grok (none is known).
