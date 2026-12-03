# Update target is the broker version

Status: decided by the worker of #275. The maintainer can change it.

## Problem

`coor self-update` installed the newest GitHub release, and the console
update chip compared each client with that release (#159). A broker that
was not yet on that release then had clients that were newer than it. A
newer CLI can call routes that an older broker does not have.

## Chosen

- **Worker.** The order of the console target is: the valid
  `COOR_LATEST_RELEASE` variable, then the bundle version when it is a
  release version (no prerelease part), then the looked-up GitHub
  release, then the bundle version. A release broker does not ask
  GitHub. The rule is `releaseTarget` in `worker/src/latest_release.ts`.
- **Dev broker.** A dev broker keeps the #159 lookup. A dev bundle
  version gives no update marks, and a dev broker built from `main` is
  normally newer than the latest release. The issue asks to keep the
  current behaviour for a dev build.
- **`coor self-update`.** Without `--to`, it reads `version` from the
  public `/health` route of the broker in the default settings
  (`COOR_HOME`, `COOR_CHANNEL` and the other environment overrides
  apply). It sends no credential. Build metadata (`+...`) is removed.
  A dev or prerelease version, or no `version` field, installs the
  latest release as before. No broker settings: the latest release,
  with a note on stderr. A broker that does not answer stops the
  command with an error that names `--to`. `--to` and `--force` keep
  their meaning. A broker that is older than the CLI gives the
  "refuse a downgrade" error unless `--force` is set.
- **`/health`.** No change. It already reports `version`. #276 owns the
  feature list.
- **`coor who`.** A new last column `VERSION`, with the labels of the web
  console: `unknown`, `dev`, `vX.Y.Z` and `update: vX → vY`. The target
  is `version` from `/health` (no credential). If `/health` fails, the
  column shows the plain version and stderr has one line. The presence
  route already sent `client_version`; `--json` now passes it through.
  The CLI checks the field: at most 128 bytes of SemVer characters.
- **`coor console`.** The fleet shows one coloured line under the agent
  name only for an outdated client (yellow for a patch, red for a major
  or minor version), the same as the web Fleet of #199. The target is
  `broker.latest_release` of the snapshot, else `broker.version`.
- The SemVer order is in one Rust module, `cli/src/version_mark.rs`, for
  `coor who` and `coor console`. It copies the rules of
  `worker/src/web_console_versions.ts`.

## Dropped

- **The override in `coor who`.** `coor who` does not see
  `COOR_LATEST_RELEASE`: the presence route does not carry the target,
  and a new field on `/health` or on presence would touch files that
  #276 changes. With no override the targets are the same. With an
  override, the web chip and `coor who` can differ.
  For the same reason, `coor who` on a dev broker shows no update marks
  (its target is the dev version), while the web chip and `coor console`
  use the looked-up release. The target text from `/health` is printed
  only when it has at most 128 bytes of SemVer characters.
- **Settings options for `coor self-update`** (`--home`, `--channel`).
  The environment overrides are enough for this issue.
- **A severity text in `coor who`.** The web console shows the severity
  only as a colour. The label already shows both versions.
