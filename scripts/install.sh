#!/usr/bin/env bash
# Release installation from GitHub Releases and gh attestation verify (docs.github.com).
set -euo pipefail

tag="${1:-latest}"
destination="${2:-$HOME/.local/bin/coor}"
kind="${3:-cli}"
repository=NeoTech/agent-swarm
if [ "$tag" = latest ]; then
  tag=$(curl --fail --silent --show-error --location --proto '=https' --tlsv1.2 --max-time 60 \
    "https://api.github.com/repos/$repository/releases/latest" | sed -n 's/.*"tag_name": *"\([^"]*\)".*/\1/p')
fi
[[ "$tag" =~ ^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]] || { echo 'Invalid release tag' >&2; exit 1; }
case "$kind" in
  worker) asset="coor-worker-$tag.tar.gz" ;;
  cli)
    case "$(uname -s):$(uname -m)" in
      Linux:x86_64) target=x86_64-unknown-linux-gnu ;;
      Linux:aarch64|Linux:arm64) target=aarch64-unknown-linux-gnu ;;
      Darwin:x86_64) target=x86_64-apple-darwin ;;
      Darwin:arm64) target=aarch64-apple-darwin ;;
      *) echo 'Unsupported platform' >&2; exit 1 ;;
    esac
    asset="coor-$tag-$target" ;;
  *) echo 'Invalid asset kind' >&2; exit 1 ;;
esac
stage=$(mktemp -d)
pending=
trap 'rm -rf "$stage"; if [ -n "$pending" ]; then rm -f "$pending"; fi' EXIT
base="https://github.com/$repository/releases/download/$tag"
for file in "$asset" SHA256SUMS; do
  curl --fail --silent --show-error --location --proto '=https' --tlsv1.2 --max-time 120 \
    --output "$stage/$file" "$base/$file"
done
expected=$(awk -v name="$asset" '$2 == name {print $1}' "$stage/SHA256SUMS")
[[ "$expected" =~ ^[[:xdigit:]]{64}$ ]] || { echo 'Missing or duplicate checksum' >&2; exit 1; }
if command -v sha256sum >/dev/null; then
  actual=$(sha256sum "$stage/$asset")
else
  actual=$(shasum -a 256 "$stage/$asset")
fi
[ "${actual%% *}" = "$expected" ] || { echo 'Checksum check failed' >&2; exit 1; }
if command -v gh >/dev/null; then
  gh attestation verify "$stage/$asset" --repo "$repository" \
    --signer-workflow "$repository/.github/workflows/release.yml"
else
  echo 'Note: gh is absent. Only the SHA-256 checksum was checked.' >&2
fi
if [ "$kind" = worker ]; then
  # Never extract paths or links supplied by an archive. Only regular build files.
  mkdir "$stage/bundle"
  tar -tzf "$stage/$asset" > "$stage/members"
  while IFS= read -r member; do
    [[ "$member" =~ ^\./([a-zA-Z0-9_-]+\.(js|json))?$ ]] || { echo 'Unsafe archive path' >&2; exit 1; }
  done < "$stage/members"
  tar -tvzf "$stage/$asset" > "$stage/types"
  if awk 'substr($0,1,1) != "-" && substr($0,1,1) != "d" {bad=1} END {exit !bad}' "$stage/types"; then
    echo 'Unsafe archive entry' >&2; exit 1
  fi
  tar -xzf "$stage/$asset" -C "$stage/bundle"
  [ ! -e "$destination" ] || { echo 'Bundle destination exists' >&2; exit 1; }
  mv "$stage/bundle" "$destination"
else
  mkdir -p "$(dirname "$destination")"
  pending=$(mktemp "$(dirname "$destination")/.coor-update.XXXXXX")
  cp "$stage/$asset" "$pending"
  chmod 755 "$pending"
  mv -f "$pending" "$destination"
  pending=
fi
printf 'Installed %s to %s\n' "$tag" "$destination"
