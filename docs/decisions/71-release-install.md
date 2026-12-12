# Release builds and checked installation

Status: proposed - waits for the maintainer.

## Choice

Create a draft release for each stable version tag. The maintainer checks
and publishes the draft. This prevents an incomplete release from becoming
`latest`. Drop automatic publication. (Changed by #456: the tag workflow
now publishes the release. See `456-release-publish.md`.)

Add a tag trigger and a manual dry run in `.github/workflows/release.yml`.
The maintainer must approve these triggers and merge this PR. Agents must
not push the first tag. A dry run builds each target and the Worker. It
uploads no artifact, creates no attestation, and creates no release.

Use five GitHub-hosted build jobs. Budget at most 150 runner minutes for
the build jobs and 30 minutes for packaging, attestation, and publication.
Actual time and charges depend on the repository plan and runner rates.
Use Linux x86_64 and arm64, macOS x86_64 and arm64, and Windows x86_64.
Use the native runner for each target. Drop cross-compilation.

Keep raw CLI binaries and one Worker archive. Include all assets in
`SHA256SUMS`. Attest the assets and the checksum file in a separate job.
Only the release job can write release contents. Only the attestation job
can write attestations and request an identity token.

Use the same scripts for first installation, self-update, and release
Worker download. This gives each path the same checks. Require SHA-256.
When `gh` is present, require provenance from this repository and its
release workflow. If `gh` is absent, print a note and check SHA-256 only.
This fallback checks download integrity. It does not prove build origin.
Drop an independent Rust download and verification path. It would repeat
the script logic and add dependencies. The CLI needs Bash and curl on
Linux and macOS, or PowerShell on Windows, for these release operations.
Worker extraction also needs tar. No new library dependency is required.

Self-update replaces the executable that started it. It refuses an older
version unless `--force` is set. Unix stages the file in the destination
folder before rename. Windows renames the old image before replacement
and restores it if replacement fails. A running Windows image can leave
an `.old` file until the process exits. Remove that file after exit.

`coor install --release <tag>` downloads and checks a temporary Worker
bundle. Existing version checks still apply. Use a CLI and Worker from
the same release. `--force` remains the explicit version override.
A deploy dry run can download release assets. It makes no Cloudflare call.

## Sources

- [GitHub artifact attestations](https://docs.github.com/en/actions/how-tos/secure-your-work/use-artifact-attestations/use-artifact-attestations)
- [GitHub-hosted runners](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)
- [GitHub CLI attestation verification](https://cli.github.com/manual/gh_attestation_verify)
