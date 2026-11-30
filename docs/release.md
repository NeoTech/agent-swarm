# Release coor

Build the CLI from source until the maintainer approves binary releases.

```bash
cargo build --release --locked -p coor
(cd worker && npm ci && npm run build)
```

## Prepare a release

1. Check that CI passed on `main`.
2. Open a release PR. Set the same version in `cli/Cargo.toml` and
   `worker/package.json`. Update `Cargo.lock` and
   `worker/package-lock.json`. For the first release, keep `0.1.0`.
3. Add a section for the version to [CHANGELOG.md](../CHANGELOG.md).
   Use the merged PRs and their Conventional Commits titles. Describe
   changes that users need to know about.
4. Get a review. The maintainer merges the PR and pushes `vX.Y.Z` from
   the release commit.
5. After approval of the tag workflow, check the draft GitHub release.
   Check the files and publish the draft when they are correct.

A breaking protocol change increments the minor version before `1.0.0`
and the major version after `1.0.0`. Development builds use
`X.Y.Z-dev.N+commit`. A version tag that agrees with the manifests gives
the version `X.Y.Z`.

The proposed workflow is in
[.github/release.yml.example](../.github/release.yml.example). It builds
the four CLI targets, the Worker archive, and `SHA256SUMS`. It adds
`LICENSE` and `NOTICE` to the draft release. GitHub attests the build
provenance of the binaries and the Worker archive. To enable the workflow
after approval, move the example to `.github/workflows/release.yml`.

## Install and upgrade

1. Download the CLI for your platform and the Worker archive from the
   same release. On Linux or macOS, use `chmod +x` on the downloaded
   CLI file. Verify the SHA-256 digests against `SHA256SUMS`. On
   Linux, run `sha256sum --check --ignore-missing SHA256SUMS` in the
   download folder. Check that the command reports both downloaded files
   as `OK`.
2. Extract the Worker archive into a new folder. Run the new CLI
   with `coor install --bundle <folder>`. See the
   [install guide](install.md) for Cloudflare setup.
3. For a protocol change, deploy a Worker that serves the old and new
   protocols for one minor release. Then upgrade the CLIs. The next
   release can remove the old protocol.
4. Run `coor doctor` on the upgraded machines. If you must restore the
   previous Worker, run `coor install --rollback`. Use a CLI that
   supports the restored protocol.

The operations probe from #20 can record `version` and `deployed_at`
from `/health` to show when the Worker version changes.
