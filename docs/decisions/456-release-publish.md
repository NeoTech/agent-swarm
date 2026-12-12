# 456: the tag workflow publishes the release

Issue: #456. The tag workflow made a draft release. A draft is not available
to `coor self-update` and to the install scripts: the download answers
`404`. For v0.1.14 a person published the draft by hand. The maintainer
asked (session of 2026-12-12) that the workflow publishes the release.

- **Status**: proposed (decided by the worker of #456). This changes the
  choice "draft release" of `71-release-install.md` and
  `23-release-process.md`.
- **Chosen**: the last job of `.github/workflows/release.yml` is `publish`.
  It runs `gh release create "$TAG" --verify-tag --generate-notes --title
  "$TAG" release/*`, without `--draft`. It needs `attest`, so it runs only
  after the build, package and attestation jobs pass. A `workflow_dispatch`
  dry run skips `package`, so `attest` and `publish` do not run and no
  release is made. The job keeps `contents: write` as its only permission.
  No trigger changes.
- **Why**: with asset files, `gh release create` makes a draft, uploads each
  asset and then publishes the release (`gh release create --help`). A
  public release thus never shows without its assets. A failed upload
  leaves a draft, not a public release. `--verify-tag` stops a release
  for a tag that is not on GitHub.
- **Re-run**: after a published release, a re-run of `publish` fails because
  a release for the tag exists. It changes nothing. After a failed upload,
  delete the draft that stays, then run the job again.
- **Latest**: the gh default is kept. GitHub marks the new release as
  `latest`. An older tag pushed after a newer release can become `latest`.
  Releases come from `main` in version order, so this does not occur in the
  normal procedure. The fix is `gh release edit <tag> --latest`
  ([release.md](../release.md)).
- **Test**: `scripts/release-workflow.test.mjs` pins the publish command, the
  order of the jobs, the tag gate and the triggers. `scripts/lint.sh` runs it
  in CI.
- **Dropped**: keep the draft and publish it by hand. The manual step
  blocked the installers and was forgotten for v0.1.14. Dropped also: a
  GitHub environment with a manual approval before `publish`. It adds a
  second manual step and a repository setting. The maintainer already
  approves the release when he pushes the tag.
