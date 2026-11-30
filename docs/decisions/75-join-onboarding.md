# Join a repository channel

Status: proposed - waits for the maintainer.

## Choice

Add `coor join` as the short path to an existing broker. Reuse the GitHub
device flow and the doctor checks. Return the assigned identity as data
from the login code. Do not parse its display text. Keep the existing
login command and its refresh behavior.

Read `.coor.toml` from the default branch through GitHub raw content.
Limit the response to 16 KiB. Send no credential and follow no redirect.
Require HTTPS for all broker addresses, including loopback addresses.
An explicit `--worker-url` skips discovery. It uses the repository
argument as the channel. This permits private repositories without a
second GitHub credential or an extra discovery failure.

Keep a settings file with the same broker, channel, and assigned agent.
Preserve its other fields. Refuse different settings without `--force`.
Check the broker and channel before sign-in. Check the assigned agent
before saving. Recheck the settings file after sign-in. Install the skill
at user level. Use `--force` for a different installed skill too.

The steps can save local state before a later step fails. Return the
error and let the user run the command again. Do not report a connection
until the doctor checks pass. Do not attempt to undo a broker token issue.

Add a POSIX shell installer because the issue specifies `curl | sh`.
Use the release asset names from #71. Check the checksum and, when `gh`
is present, the attestation. Build from the full `main` checkout only
when the latest-release API returns 404. The full checkout keeps the
skill file that the CLI build reads. Do not build after a network error,
a checksum error, or an attestation error. No workflow trigger is added.
The release work in #71 must keep these source and POSIX shell paths.

## Reason

These choices give collaborators the two commands in #75. They preserve
credential handling, assigned identities, and error reporting. Tests use
local HTTP mocks, temporary user folders, and command stubs.

## Dropped options

- A second sign-in implementation: it could differ from the login rules.
- A repository skill install: the user requested a user skill.
- An automatic settings replacement: it could disconnect another agent.
- An HTTP broker exception: it could send credentials in clear text.
- A source build after each release failure: it could hide a failed check.
- A Bash-only script: it cannot run through the specified `sh` command.
