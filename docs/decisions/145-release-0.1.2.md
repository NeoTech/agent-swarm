# 145: Prepare release 0.1.2

Status: proposed - waits for the maintainer.

## Choice

Set the CLI and Worker package versions to 0.1.2. Update both lock files.
List the merged PRs since v0.1.1 in the 0.1.2 changelog section.
Use the existing test suites and release checks. Add no code or dependency.

## Reason

Issue #145 requests release mechanics only. The changelog must include the
TUI console, web console, fixes and operator documentation in this release.
The existing tests check the build version and release installation.

## Options not used

Do not limit the changelog to the main items in the issue. Include the other
merged changes since v0.1.1 so operators can see the full release content.
Do not add a release tag or publish assets. The owner makes the tag after
this change merges.
