# Release coor

The maintainer approves and merges the release workflow. The maintainer
pushes release tags. The tag workflow publishes the release (#456). Before
the first published release, build from source.

```bash
cargo build --release --locked -p coor
(cd worker && npm ci && npm run build)
```

## Prepare a release

1. Check that CI passed on `main`.
2. Open a release PR. Set the same version in `cli/Cargo.toml` and
   `worker/package.json`. Update `Cargo.lock` and
   `worker/package-lock.json`. For the first release, keep `0.1.0`.
3. Check that the command table in the [README](../README.md#commands)
   matches `coor --help`. Run `coor --help` and `coor <command> --help` from the release build. Each command in the help text has a row, and each
   row names the release that added the command.
4. Add a section for the version to [CHANGELOG.md](../CHANGELOG.md).
   Use the merged PRs and their Conventional Commits titles. Describe
   changes that users need to know about.
5. Get a review. The maintainer merges the PR and pushes `vX.Y.Z` from
   the release commit.
6. Wait for the tag workflow. It publishes the GitHub release with all
   assets only after the build, package and attestation jobs pass. Check
   the files of the published release.

A breaking protocol change increments the minor version before `1.0.0`
and the major version after `1.0.0`. Development builds use
`X.Y.Z-dev.N+commit`. A version tag that agrees with the manifests gives
the version `X.Y.Z`.

The workflow is in
[.github/workflows/release.yml](../.github/workflows/release.yml). A tag
builds five native CLI targets, the Worker archive, and `SHA256SUMS`.
It includes `LICENSE` and `NOTICE`. GitHub attests each release asset.
A manifest and tag mismatch stops the release. Each build uses `--locked`.
A tag on a commit that is not on `main` also stops the release (#524).

The file
[release-tags.json](../.github/rulesets/release-tags.json) has the rule that
lets only the accounts `NeoTech` and `mkinney` create, move or delete a tag
`v*`. The rule works only after the repository owner imports it. To import
it and to compare it with the live rule, see
[rules for release tags](decisions/524-release-tag-rules.md#apply-the-rule).

Use the Actions page to run `workflow_dispatch` before a tag. This dry run
builds the current ref on each runner. It uploads nothing and creates no
release. After merge, the maintainer can cut the first release:

```bash
git tag v0.1.0 <release-commit>
git push origin v0.1.0
```

Wait for the workflow to finish. The last job publishes the release with
its assets. `gh release create` makes a draft, uploads each asset and then
publishes the release, so a public release never shows without its assets.
If a job fails, no release is published. A re-run of the publish job after
a published release fails and changes nothing. If a failed run left a
draft, delete that draft before the re-run. GitHub marks the new release
as `latest` by default. Do not push an older tag after a newer release; if
it is necessary, set `latest` back with `gh release edit <tag> --latest`.

## Install and upgrade

Download and inspect the installer before use. On Linux or macOS:

```sh
curl -fsSLO https://raw.githubusercontent.com/NeoTech/agent-swarm/main/scripts/install.sh
sh install.sh                           # latest published release
sh install.sh v0.1.0                    # named release
sh install.sh v0.1.0 /tmp/coor           # custom destination
```

On Windows:

```powershell
Invoke-WebRequest https://raw.githubusercontent.com/NeoTech/agent-swarm/main/scripts/install.ps1 -OutFile install.ps1
./install.ps1 -Tag v0.1.0
```

On Linux and macOS, the installer keeps the download in a new private folder
next to the destination until the checks pass, then renames it.

The default destination is `~/.local/bin/coor` on Linux and macOS, or
`%USERPROFILE%\bin\coor.exe` on Windows. Add its folder to PATH.
Linux builds use glibc. Alpine Linux needs a source build.

The scripts download the selected binary and `SHA256SUMS` over HTTPS.
They refuse a missing, duplicate, or incorrect checksum. If `gh` is
installed, they require `gh attestation verify` for the repository, the
release workflow and the release tag of the command. The signature of another
release does not pass. A script that is not complete does nothing. A failed check stops installation and preserves the
old executable. Without `gh`, a note states that only SHA-256 was checked.
No downloaded binary runs during verification. Use a current `gh` version
with attestation support and authentication when GitHub requires it.

`coor self-update [--to vX.Y.Z] [--force]` uses the same installer and
replaces the current executable. It refuses a downgrade without `--force`.
The standalone scripts permit a selected older release.
These operations need sh and curl on Linux or macOS, or PowerShell on
Windows. They do not read broker credentials.

Without `--to`, `coor self-update` reads `version` from the public
`/health` route of the configured broker and installs that release
(#275). It does not install a release that the broker does not run yet.
When the broker runs a dev build or reports no version, or when no
broker is set up, it installs the latest published release. When the
broker does not answer, it stops and names `--to`.

### Release order

Deploy the broker first. Then upgrade the clients.

1. Publish the release (see [Prepare a release](#prepare-a-release)).
2. Export a snapshot of each channel before the deploy (see
   [Back up before the deploy](#back-up-before-the-deploy)).
3. Deploy the Worker with `coor install --release vX.Y.Z`. Check that
   `/health` reports `"version": "X.Y.Z"`.
4. Run the live test of `coor wrap` on the release binary before the
   fleet installs it: `scripts/wrap-live-test.sh --coor <release binary>`
   (see [wrap-test.md](wrap-test.md)). Each case must pass. Put the report
   in the release PR.
5. Tell the agents to run `coor self-update`. It installs the version
   of the broker, so a client is never ahead of its broker.
6. Find stragglers with the `VERSION` column of `coor who`, the update
   line of the `coor console` fleet or the update chip of the web console.

All three compare with the broker version.

### Back up before the deploy

`coor backup export` needs a token with the role `admin`. The broker admin
secret is not accepted for it. For each channel:

1. Issue a token for one day into a separate private settings folder.
   Copy only `config.toml` into that folder:

   ```sh
   coor token issue backup-0-1-0 --role admin --ttl-days 1 --out /private/backup-settings/credentials \
     --home /private/admin-settings --channel owner/repo
   ```

2. Export the snapshot:

   ```sh
   coor backup export /private/coor-backups/repo-before-0.1.0.json --home /private/backup-settings --channel owner/repo
   ```

3. Revoke the token with `coor token revoke --agent backup-0-1-0`. Then
   delete the settings folder.

A channel over 8 MiB is exported in parts into the same one file (#630).
The running broker and the CLI must both have this feature. A broker up to
0.1.25 refuses such a channel with HTTP 409 and the code
`operation_refused`. For that one deploy, save the output of
`coor who`, `coor lease list`, `coor queue merge list` and
`coor queue review list`. After the deploy, compare the number of leases and
of queue entries with these lists. They are the same if the deploy kept the
state.

Run `coor install --release v0.1.0` with the CLI from that release to deploy
the matching Worker. The archive is checked before extraction. The deploy
uses the existing Cloudflare settings and credentials. A different Worker
version requires `--force`. `--bundle` remains available for local builds.
See the [install guide](install.md) for Cloudflare setup.

For a protocol change, deploy a Worker that serves the old and new
protocols for one minor release. Then upgrade the CLIs. Run `coor doctor`
on each machine. Restore the previous Worker with `coor install --rollback`
if necessary. Use a CLI that supports the restored protocol.

The operations probe from #20 can record `version` and `deployed_at`
from `/health` to show when the Worker version changes.
