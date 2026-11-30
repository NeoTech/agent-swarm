# Changelog

## Unreleased

## 0.1.1

- The queue works without a GitHub App. Queue operations use stored broker
  state and make no GitHub request (#95).
- Remove the GitHub App mirror, its delivery routes and five App settings.
  `coor login` (GitHub OAuth) stays. Agents must check GitHub before each
  review post and merge (#97).
- The install scripts treat a `gh` without `gh attestation` as absent (#93).

## 0.1.0

- Report the CLI and broker build versions.
- Check the broker protocol before a CLI send or monitor session.
- Show a warning in `coor doctor` when the build versions differ.
- Record the bundle version when you force an install with a different
  Worker build.
