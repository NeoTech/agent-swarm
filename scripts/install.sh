#!/bin/sh
# CLI and Worker installation from GitHub Releases, checksum files, gh attestation verify (docs.github.com), and a source build when no release exists (issues #71, #75).
# The shell runs a piped script while it reads it. All steps are in main, and the
# last line starts it: a script that is not complete does nothing (issue #649).
main() {
set -eu

tag=${1:-latest}
destination=${2:-$HOME/.local/bin/coor}
kind=${3:-cli}
repository=NeoTech/agent-swarm
source_build=0
# update: the cli asset over a running coor (coor self-update); no first-install hints (issue #416).
case "$kind" in
  cli|worker|update) ;;
  *) echo 'Invalid asset kind.' >&2; exit 1 ;;
esac
# The staging folder (mode 700) is next to the destination, not in the temporary
# folder. The last step is then one rename.
mkdir -p "$(dirname "$destination")"
stage=$(mktemp -d "$(dirname "$destination")/.coor-install.XXXXXX")
trap 'rm -rf "$stage"' 0
trap 'exit 1' HUP INT TERM

# Issue #454: the release page answers with a redirect to .../releases/tag/<tag>, and
# GitHub does not count it in the API rate limit (60 requests each hour for each IP
# address without a token). The API route is only the second source.
if [ "$tag" = latest ]; then
  page=$(curl --silent --proto '=https' --tlsv1.2 --max-time 60 --output /dev/null \
    --write-out '%{http_code} %{redirect_url}' \
    "https://github.com/$repository/releases/latest" 2>/dev/null) || page=
  case "$page" in
    30[1278]" https://github.com/$repository/releases/tag/"*) found=${page#* https://github.com/$repository/releases/tag/} ;;
    *) found= ;;
  esac
  if printf '%s\n' "$found" | LC_ALL=C grep -Eq '^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$'; then
    tag=$found
  else
    echo 'Note: the release page gave no release tag. Asking the GitHub API.' >&2
  fi
fi

# Keep an HTTP failure distinct from an absent release. Never build after a
# failed checksum, a failed attestation, or an unavailable GitHub API.
if [ "$tag" = latest ]; then
  status=$(curl --silent --show-error --location --proto '=https' --proto-redir '=https' --tlsv1.2 --max-time 60 \
    --output "$stage/release.json" --dump-header "$stage/headers" --write-out '%{http_code}' \
    "https://api.github.com/repos/$repository/releases/latest") || status=000
  header() { tr -d '\r' < "$stage/headers" 2>/dev/null | awk -v name="$1:" 'tolower($1) == name {print $2}' | tail -n 1; }
  case "$status" in
    200) tag=$(sed -n 's/.*"tag_name": *"\([^"]*\)".*/\1/p' "$stage/release.json") ;;
    404) source_build=1 ;;
    403|429)
      reset=$(header x-ratelimit-reset)
      wait=$(header retry-after)
      if [ "$status" = 429 ] || [ "$(header x-ratelimit-remaining)" = 0 ] || [ -n "$wait" ]; then
        case "$reset" in ''|*[!0-9]*) reset= ;; esac
        case "$wait" in ''|*[!0-9]*) wait= ;; esac
        if [ -z "$reset" ] && [ -n "$wait" ]; then reset=$(( $(date +%s) + wait )); fi
        when='The reset time is unknown.'
        if [ -n "$reset" ]; then
          at=$(date -u -d "@$reset" '+%Y-%m-%dT%H:%M:%SZ' 2>/dev/null || date -u -r "$reset" '+%Y-%m-%dT%H:%M:%SZ' 2>/dev/null || echo "$reset (UNIX time)")
          when="It resets at $at."
        fi
        printf 'The GitHub API rate limit is reached (HTTP %s, no requests remain for this IP address). %s\n' "$status" "$when" >&2
        printf 'Name the release now: sh install.sh vX.Y.Z, or coor self-update --to vX.Y.Z.\n' >&2
        exit 1
      fi
      echo "Cannot find the latest release (HTTP $status). Try again later, or name the release: sh install.sh vX.Y.Z." >&2; exit 1 ;;
    *) echo 'Cannot find the latest release. Try again later, or name the release: sh install.sh vX.Y.Z.' >&2; exit 1 ;;
  esac
fi

if [ "$source_build" = 1 ]; then
  [ "$kind" != worker ] || { echo 'No release exists. A Worker bundle needs a release.' >&2; exit 1; }
  command -v cargo >/dev/null 2>&1 || { echo 'No release exists. Install Rust 1.89 or later, then run this script again.' >&2; exit 1; }
  command -v git >/dev/null 2>&1 || { echo 'The source build needs git.' >&2; exit 1; }
  echo 'No release exists. Build coor from the main branch with Cargo.' >&2
  # A full checkout keeps the sibling skill file used by include_str!.
  git clone --quiet --branch main "https://github.com/$repository.git" "$stage/source"
  cargo build --release --locked --manifest-path "$stage/source/Cargo.toml" -p coor --target-dir "$stage/target"
  binary="$stage/target/release/coor"
else
  printf '%s\n' "$tag" | LC_ALL=C grep -Eq '^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$' || { echo 'Invalid release tag.' >&2; exit 1; }
  if [ "$kind" = worker ]; then
    asset="coor-worker-$tag.tar.gz"
  else
    case "$(uname -s):$(uname -m)" in
      Linux:x86_64) target=x86_64-unknown-linux-gnu ;;
      Linux:aarch64|Linux:arm64) target=aarch64-unknown-linux-gnu ;;
      Darwin:x86_64) target=x86_64-apple-darwin ;;
      Darwin:arm64) target=aarch64-apple-darwin ;;
      *) echo 'Unsupported platform.' >&2; exit 1 ;;
    esac
    asset="coor-$tag-$target"
  fi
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
  # gh 2.49 added `gh attestation`; an older gh (Ubuntu 24.04 ships 2.46) counts as absent (issue: install fails with
  # 'unknown command "attestation" for "gh"').
  if command -v gh >/dev/null 2>&1 && gh attestation --help >/dev/null 2>&1; then
    # The identity has the tag: the build of another release does not pass (issue #649).
    gh attestation verify "$stage/$asset" --repo "$repository" \
      --cert-identity "https://github.com/$repository/.github/workflows/release.yml@refs/tags/$tag"
  else
    echo 'Note: gh is absent or older than 2.49 (no gh attestation). Only the SHA-256 checksum was checked.' >&2
  fi
  binary="$stage/$asset"
fi

if [ "$kind" = worker ]; then
  # Never extract paths or links supplied by an archive. Only regular build files.
  mkdir "$stage/bundle"
  tar -tzf "$binary" > "$stage/members"
  while IFS= read -r member; do
    printf '%s\n' "$member" | LC_ALL=C grep -Eq '^\./([a-zA-Z0-9_-]+\.(js|json))?$' || { echo 'Unsafe archive path.' >&2; exit 1; }
  done < "$stage/members"
  tar -tvzf "$binary" > "$stage/types"
  if awk 'substr($0,1,1) != "-" && substr($0,1,1) != "d" {bad=1} END {exit !bad}' "$stage/types"; then
    echo 'Unsafe archive entry.' >&2; exit 1
  fi
  tar -xzf "$binary" -C "$stage/bundle"
  [ ! -e "$destination" ] || { echo 'Bundle destination exists.' >&2; exit 1; }
  mv "$stage/bundle" "$destination"
  printf 'Installed the %s Worker bundle to %s.\n' "$tag" "$destination"
  exit 0
fi
chmod 755 "$binary"
mv -f "$binary" "$destination"
# The caller prints "Updated coor X -> Y".
if [ "$kind" = update ]; then
  exit 0
fi
printf 'Installed coor to %s.\n' "$destination"
case ":$PATH:" in
  *":$(dirname "$destination"):"*) ;;
  *) printf 'Add %s to PATH, then run coor join <owner/repo>.\n' "$(dirname "$destination")" ;;
esac
}

# In braces, so that a part of this line is not a command.
{ main "$@"; exit; }
