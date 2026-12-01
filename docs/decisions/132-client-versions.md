# Agent client versions

Status: proposed - waits for the maintainer.

## Reported version

Read `User-Agent: coor/<semver>` at the Worker boundary. Forward only the
validated version with the internal credential. Check it again in the
channel object. Store it only after admission succeeds. Do not copy the
header, token, or other request fields into the message log.

Use a separate SQLite table for each channel. Write a version only when
it changes. A request without a valid version changes the value to null.
Presence and console snapshots read the latest value for the agent.
Remove version records with expired agent records and credentials.

Limit the version to 128 characters. Reject known token forms. This
bounds storage and keeps secrets in known token forms out of the report.
A version is client data. It grants no permission.

## Release target and support policy

Use the deployed bundle version as the release target. An operator can
set `COOR_LATEST_RELEASE` to a valid version to override this value.
This follows the bundle option in #132. Do not make a release lookup on
each request. The bundle installed by `coor install --release` already
contains its release version. No installer change is necessary.

Show an older patch release in amber. Show an older major or minor
release in red. This is the proposed support policy until the maintainer
sets a different range. This indicator does not refuse a client request.
Keep the existing protocol admission check.

Show dev builds in grey. Do not flag them. Do not flag unknown versions
or versions newer than the target. A dev release target does not cause
update warnings. Build metadata does not change version order.

Drop a release lookup because it adds network work to the broker.
Drop a new support-range setting because there is no separate support
range in the current protocol. The maintainer can change this policy.

## Console

Append Version after Live leases. Keep the existing fleet column order.
Use the same cell as a labelled card line on mobile. Show the column to
viewers and operators. Save the Outdated filter with other view settings.
The filter uses the same version state as the version indicator.
