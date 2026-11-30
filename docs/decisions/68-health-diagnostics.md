# 68. Health probe diagnostics

Status: proposed - waits for the maintainer

## Evidence

Commit `2361e65` answered public health requests with static version data.
It did not call a Durable Object. The current code calls the fixed
`_probe` object. The previous deployment does not prove that this object
worked before the login change.

The current public route returns HTTP 200 in local workerd with
`COOR_DEV_AUTH` absent. The object returns sequence zero and the build
version. The local test does not reproduce the reported live failure.
The cause on the live broker remains unknown.

## Proposed change

Keep the current probe and its generic public error response. Log the
object status and error text for a failed probe. Log the error name and
message when a probe throws. Read at most 8,192 bytes of error data and
limit each detail to 1,024 characters. Remove configured Worker secrets,
coor tokens, GitHub token forms, long credential-like strings and control
characters before writing the detail. A body read failure retains the
object status in the diagnostic.

Do not change the object name or skip its storage check without evidence.
These changes could hide a storage failure. Do not attribute the failure
to login without a failing test or a runtime diagnostic.

## Remaining work

Get a sanitized runtime diagnostic from the failed live probe. Reproduce
that failure locally, then fix its cause with a test that fails first.
Confirm HTTP 200 and the version after the next authorized deployment.
This patch adds diagnostics only. It does not establish a fix for #68.
