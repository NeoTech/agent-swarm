# A credential has a broker, and a build has a release tag

Issue: #649. Status: taken alone, the maintainer reviews later.

## Chosen

- **The table `[brokers]` in the `credentials` file.** It has the broker address
  of each agent token, console token and admin secret. Each load of a credential
  gets the address of the command and compares the scheme, host, port and path.
- **A credential with no entry is for the `worker_url` of `config.toml`** in the
  same folder. With no such address, the address that the user gives counts. So
  a file of an older coor, and a file that a person writes, work with no change.
- **`coor join` writes the missing entries before it changes `config.toml`.** A
  store of one credential does the same for the others.
- **`coor wrap` writes them at its start.** Its checks read the file again, and a
  session keeps its broker when `config.toml` changes (#579).
- **`coor join` does not use a discovered address for a credential with no known
  broker.** `--worker-url` or `COOR_WORKER_URL` names the broker.
- **The CLI reads `X-OAuth-Scopes` from `GET /user` of GitHub** before the token
  goes to the broker. A token with a scope that the CLI did not ask for is not
  sent. A GitHub App token has no scopes, so its answer can have no header.
- **The sign-in shows the broker address and the client ID** before the code.
- **The installers use `--cert-identity` with the workflow and the tag** in place
  of `--signer-workflow`. The certificates of v0.1.21 and v0.1.22 have this
  identity. `gh` 2.49 has the option; `--signer-workflow` came later.
- **All installer steps are in one function**, and the last line starts it.

## Why

One settings folder can have credentials of more than one broker. Each one
names its broker, as each outbox entry does.

A user asks for one release tag. The check gives the answer for that tag.

## Dropped

- One credentials file for each broker. Older clients could not read it.
- An entry in the file of `coor token issue --out`. That file moves to another
  folder, and the `config.toml` there names the broker.
- A stored client ID for each broker. The owner of a broker can change the app,
  and the scope check does not need it.
- A start of the downloaded binary to read its version. The installer never runs
  an asset (#71). The tag in the signature gives the answer when `gh` is present.
- A rule that `gh` must be present. That is a decision of the maintainer.

## Validation

`cli/src/credentials_broker_tests.rs`, `cli/src/join/broker_tests.rs`,
`cli/src/login_scope_tests.rs` and `scripts/install.test.mjs`. A run of
`gh attestation verify` with the new option against a real release was not made.

## Sources

- [Scopes for OAuth apps](https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/scopes-for-oauth-apps)
- [gh attestation verify](https://cli.github.com/manual/gh_attestation_verify)
