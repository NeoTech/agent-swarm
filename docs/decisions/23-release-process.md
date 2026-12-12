# 23 Release process

**Status** — proposed - waits for the maintainer.

- Use semantic versions and the same version for the CLI and Worker.
  Start with `v0.1.0`. Keep rolling versions between tags so operators
  can identify each build.
- Use the target list from the decision comment on #23. Build Linux
  x86_64, macOS x86_64 and arm64, and Windows x86_64. Defer Linux arm64
  from the initial proposal.
- Use one GitHub Actions run per release tag. Keep the workflow outside
  `.github/workflows/` until the maintainer approves the tag trigger.
  Build from source until approval.
- Attach the Worker archive from the same commit. Use the existing
  `coor install --bundle` option with the extracted folder. Keep the CLI
  and Worker as separate files so the same Worker archive serves all
  four targets.
- Attach SHA-256 checksums and use GitHub build provenance attestations.
  Defer code signing. Create a draft so the maintainer can check the
  files before publication. (Changed by #456: the tag workflow publishes
  the release.)
- Check public health before a send or monitor connection. Use the
  protocol header to protect requests if a deployment changes after
  that check. Accept requests from v1 clients that omit the header
  during the upgrade. Accept a legacy v1 subscription answer after a
  successful health check.
