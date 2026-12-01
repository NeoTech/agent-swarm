# Operator commands

Status: proposed - waits for the maintainer.

## Choice

Use `kind: "command"`, a `command: {cmd, args}` object and a plain `body`.
Use `reply_to` for an answer. Keep the existing message endpoint, retry
key, retention, output gate and protocol version. Add the new kind to the
CLI reader so a command does not stop the monitor.

Permit full web logins, admin tokens and coordinator tokens to send
commands. Refuse GitHub console sessions, read-only logins and other roles.
The issue names full web login explicitly. Do not extend that permission
to other console credentials. Audit the authenticated sender on each new
command in the message transaction. A retry adds no audit entry.

The broker accepts unknown command names. It checks structure and limits,
but the fleet owns command behavior. Names have at most 64 characters.
Each command has at most 32 string arguments of at most 256 UTF-8 bytes.
Use generic templates for review, pause, resume and status in the page.

Keep command data and reply references in the existing SQLite `extra`
column. Read existing operator objects without a migration. Backups keep
and check both formats. This avoids a table change and preserves old logs.

Group loaded answers with their loaded parent in Recent messages. Search
keeps the complete thread. An answer with no loaded parent stays visible.
The reference gives no action authority and does not prove execution.

## Reason and alternatives

The issue asks the broker to carry commands, not run them. A server command
allowlist would prevent a team from adding its own commands. A new endpoint
or log would repeat the delivery and retry logic. A protocol version change
would stop older readers for all messages. An older reader already stops
safely on an unknown kind. Upgrade fleet readers before sending commands.

No dependency is added. No deployment or real account test is needed.
