# Operator runbook and web console help

Status: proposed - waits for the maintainer.

Use one operator runbook for daily broker administration. Link it from the
README, the admin guide and the full-access web console. Keep outage and
reference details in their existing guides.

Use a native disclosure control for Admin help. It needs no new dependency
or request. Render it only for a full login. Copy only the public hash
command and line format. Report clipboard failure with a manual copy step.
Do not read, edit or expose configured secrets through this control.

Keep the current authentication design. The metrics credential is a
channel token with the admin role, not the broker admin secret. State its
full channel permission. Mark live operations and identify local mock test
coverage. Do not run deployment or release operations for this issue.

No new maintainer decision is required. A separate help page and a secret
management API were not selected because the requested help needs neither.
