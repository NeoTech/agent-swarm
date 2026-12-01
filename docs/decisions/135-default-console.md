# Include the console in default builds

Status: accepted. The maintainer selected option 1 in issue #135.

## Choice

Set `default = ["console"]` in `cli/Cargo.toml`. Release binaries and
source builds include the terminal console without an extra feature flag.
Keep the optional dependencies and the `console` feature. A source build
can still use `--no-default-features` to omit the terminal console.

This choice replaces the default build choice in decision #101. It adds
Ratatui and Crossterm to default builds. Both dependencies already exist.
It does not change authentication, message delivery or broker operations.

Do not add `--features console` to `release.yml`. A default feature keeps
the local build and release build consistent. Do not start a release or
change the version in this work. The maintainer controls releases.

## Tests

Check that the manifest enables `console` by default. Run
`coor console --help` from the default test binary with a temporary
settings path. Check for exit code 0 and console usage text. Check that
help does not create the settings folder. The test needs no token, network
or interactive terminal. Gate the help test on the `console` feature so
that explicit feature-off tests still pass.
