# Dependency updates

The maintainer owns the dependency pins. A project contributor can prepare
an update for review. Review the pins in `Cargo.lock` and
`worker/package-lock.json` once each month.

Update the smallest set of dependencies that meets the need. Review the
version changes, licences and lockfile diff. Use the checked-in Rust
lockfile and the exact Worker versions. Use `npm ci` to install the
Worker dependencies for tests. Run the CLI and Worker tests and
`scripts/lint.sh` before review.

The gate runs `cargo audit` and `npm audit` against the lockfiles.
The audits need network access to the RustSec advisory database and
the npm registry. Install the tools listed in the
[build instructions](../README.md#build-and-test).

For a security advisory, open an issue when you find it and start the
update before the monthly review. If a fix is available, prepare a
separate PR with the advisory ID, affected versions, fixed version
and test results. Ask for prompt review. If a fix is unavailable,
record the affected use and the temporary measure in the issue for
the maintainer to review.
