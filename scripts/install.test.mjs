// Mock installer checks for issue #75; GitHub Releases and Cargo commands run only as local stubs.
import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, existsSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";

const installer = resolve("scripts/install.sh");
const binary = "mock-cli-content\n";
const checksum = createHash("sha256").update(binary).digest("hex");
const stub = `#!/bin/sh
set -eu
case "$(basename "$0")" in
  curl)
    out=; status=no
    while [ "$#" -gt 0 ]; do
      case "$1" in
        --output) out=$2; shift ;;
        --write-out) status=yes; shift ;;
        https://*) url=$1 ;;
      esac
      shift
    done
    case "$url" in
      */releases/latest)
        [ "$SCENARIO" != transport ] || exit 7
        printf '{"tag_name":"v0.1.0"}' > "$out"
        if [ "$SCENARIO" = source ]; then printf 404
        elif [ "$SCENARIO" = api-error ]; then printf 500
        else printf 200; fi ;;
      */SHA256SUMS)
        if [ "$SCENARIO" = checksum ]; then printf '%064d  coor-v0.1.0-x86_64-unknown-linux-gnu\\n' 0 > "$out"
        else cp "$FIXTURE/checksum" "$out"; fi ;;
      */coor-*) cp "$FIXTURE/binary" "$out" ;;
      *) exit 8 ;;
    esac ;;
  git)
    [ "$SCENARIO" = source ] || exit 9
    for last do :; done
    mkdir -p "$last/skill/coor"
    printf 'source' > "$last/Cargo.toml" ;;
  cargo)
    printf 'build' > "$FIXTURE/built"
    while [ "$#" -gt 0 ]; do
      if [ "$1" = --target-dir ]; then target=$2; shift; fi
      shift
    done
    mkdir -p "$target/release"
    cp "$FIXTURE/binary" "$target/release/coor" ;;
  uname) if [ "$1" = -s ]; then printf Linux; else printf x86_64; fi ;;
  gh)
    if [ "$SCENARIO" = old-gh ] && [ "$1" = attestation ]; then echo 'unknown command "attestation" for "gh"' >&2; exit 1; fi
    if [ "$1" = attestation ] && [ "\${2:-}" = --help ]; then exit 0; fi
    [ "$SCENARIO" != attestation ] ;;
esac
`;

/** Run the installer with stub tools in a new folder; `check` gets the result, the destination and the folder. */
function withInstaller(scenario, args, check) {
  const folder = mkdtempSync(join(tmpdir(), "coor-install-"));
  try {
    const bin = join(folder, "bin");
    mkdirSync(bin);
    for (const tool of ["curl", "git", "cargo", "uname", "gh"]) {
      writeFileSync(join(bin, tool), stub, { mode: 0o755 });
    }
    writeFileSync(join(folder, "binary"), binary);
    writeFileSync(join(folder, "checksum"), `${checksum}  coor-v0.1.0-x86_64-unknown-linux-gnu\n`);
    const destination = join(folder, "destination", "coor");
    const result = spawnSync("sh", [installer, ...args(destination)], {
      env: { ...process.env, HOME: folder, PATH: `${bin}:${process.env.PATH}`, FIXTURE: folder, SCENARIO: scenario },
      encoding: "utf8",
    });
    check(result, destination, folder);
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
}

// Issue #416: a first install gives the PATH and join hints; an update (coor self-update) prints nothing.
test("installer: a first install gives the first-install hints", () => {
  withInstaller("release", (destination) => ["v0.1.0", destination, "cli"], (result, destination) => {
    assert.equal(result.status, 0, result.stderr);
    assert.equal(readFileSync(destination, "utf8"), binary);
    assert.match(result.stdout, /Installed coor to/);
    assert.match(result.stdout, /to PATH, then run coor join/);
  });
});

test("installer: an update gives no first-install hints", () => {
  withInstaller("release", (destination) => ["v0.1.0", destination, "update"], (result, destination) => {
    assert.equal(result.status, 0, result.stderr);
    assert.equal(readFileSync(destination, "utf8"), binary);
    assert.equal(result.stdout, "");
    assert.doesNotMatch(result.stderr, /PATH|coor join/);
  });
});

for (const scenario of ["source", "release", "old-gh", "checksum", "attestation", "api-error", "transport"]) {
  test(`installer: ${scenario}`, () => {
    withInstaller(scenario, (destination) => ["latest", destination], (result, destination, folder) => {
      const success = scenario === "source" || scenario === "release" || scenario === "old-gh";
      assert.equal(result.status === 0, success, result.stderr);
      assert.equal(existsSync(destination), success);
      assert.equal(existsSync(join(folder, "built")), scenario === "source");
      if (success) assert.equal(readFileSync(destination, "utf8"), binary);
      // a gh without `gh attestation` (older than 2.49) counts as absent: checksum only, with a note
      if (scenario === "old-gh") assert.match(result.stderr, /older than 2\.49/);
    });
  });
}
