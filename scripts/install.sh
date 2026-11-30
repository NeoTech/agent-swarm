#!/bin/sh
# CLI installation from the GitHub Releases API, checksum files, and a source build when no release exists (issue #75).
set -eu

tag=${1:-latest}
destination=${2:-$HOME/.local/bin/coor}
repository=NeoTech/agent-swarm
source_build=0
stage=$(mktemp -d)
pending=
trap 'rm -rf "$stage"; if [ -n "$pending" ]; then rm -f "$pending"; fi' 0
trap 'exit 1' HUP INT TERM

# Keep an HTTP failure distinct from an absent release. Never build after a
# failed checksum, a failed attestation, or an unavailable GitHub API.
if [ "$tag" = latest ]; then
  status=$(curl --silent --show-error --location --proto '=https' --proto-redir '=https' --tlsv1.2 --max-time 60 \
    --output "$stage/release.json" --write-out '%{http_code}' \
    "https://api.github.com/repos/$repository/releases/latest")
  case "$status" in
    200) tag=$(sed -n 's/.*"tag_name": *"\([^"]*\)".*/\1/p' "$stage/release.json") ;;
    404) source_build=1 ;;
    *) echo 'Cannot find the latest release. Try again later.' >&2; exit 1 ;;
  esac
fi

if [ "$source_build" = 1 ]; then
  command -v cargo >/dev/null 2>&1 || { echo 'No release exists. Install Rust 1.89 or later, then run this script again.' >&2; exit 1; }
  command -v git >/dev/null 2>&1 || { echo 'The source build needs git.' >&2; exit 1; }
  echo 'No release exists. Build coor from the main branch with Cargo.' >&2
  # A full checkout keeps the sibling skill file used by include_str!.
  git clone --quiet --branch main "https://github.com/$repository.git" "$stage/source"
  cargo build --release --locked --manifest-path "$stage/source/Cargo.toml" -p coor --target-dir "$stage/target"
  binary="$stage/target/release/coor"
else
  printf '%s\n' "$tag" | LC_ALL=C grep -Eq '^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$' || { echo 'Invalid release tag.' >&2; exit 1; }
  case "$(uname -s):$(uname -m)" in
    Linux:x86_64) target=x86_64-unknown-linux-gnu ;;
    Linux:aarch64|Linux:arm64) target=aarch64-unknown-linux-gnu ;;
    Darwin:x86_64) target=x86_64-apple-darwin ;;
    Darwin:arm64) target=aarch64-apple-darwin ;;
    *) echo 'Unsupported platform.' >&2; exit 1 ;;
  esac
  asset="coor-$tag-$target"
  base="https://github.com/$repository/releases/download/$tag"
  for file in "$asset" SHA256SUMS; do
    curl --fail --silent --show-error --location --proto '=https' --proto-redir '=https' --tlsv1.2 --max-time 120 \
      --output "$stage/$file" "$base/$file"
  done
  expected=$(awk -v name="$asset" '$2 == name {print $1}' "$stage/SHA256SUMS")
  [ "${#expected}" = 64 ] || { echo 'Missing or duplicate checksum.' >&2; exit 1; }
  case "$expected" in *[!a-fA-F0-9]*) echo 'Invalid checksum.' >&2; exit 1 ;; esac
  if command -v sha256sum >/dev/null 2>&1; then
    actual=$(sha256sum "$stage/$asset")
  else
    actual=$(shasum -a 256 "$stage/$asset")
  fi
  [ "${actual%% *}" = "$expected" ] || { echo 'Checksum check failed.' >&2; exit 1; }
  if command -v gh >/dev/null 2>&1; then
    gh attestation verify "$stage/$asset" --repo "$repository" \
      --signer-workflow "$repository/.github/workflows/release.yml"
  else
    echo 'Note: gh is absent. Only the SHA-256 checksum was checked.' >&2
  fi
  binary="$stage/$asset"
fi
mkdir -p "$(dirname "$destination")"
pending=$(mktemp "$(dirname "$destination")/.coor-install.XXXXXX")
cp "$binary" "$pending"
chmod 755 "$pending"
mv -f "$pending" "$destination"
pending=
printf 'Installed coor to %s.\n' "$destination"
case ":$PATH:" in
  *":$(dirname "$destination"):"*) ;;
  *) printf 'Add %s to PATH, then run coor join <owner/repo>.\n' "$(dirname "$destination")" ;;
esac
