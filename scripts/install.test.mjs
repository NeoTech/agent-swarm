// Mock installer checks for issue #75; GitHub Releases and Cargo commands run only as local stubs.
import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, readdirSync, existsSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";

const installer = resolve("scripts/install.sh");
const binary = "mock-cli-content\n";
const checksum = createHash("sha256").update(binary).digest("hex");
const stub = `#!/bin/sh
set -eu
case "$(basename "$0")" in
  curl)
    out=; headers=/dev/null
    while [ "$#" -gt 0 ]; do
      case "$1" in
        --output) out=$2; shift ;;
        --dump-header) headers=$2; shift ;;
        --write-out) shift ;;
        https://*) url=$1 ;;
      esac
      shift
    done
    echo "$url" >> "$FIXTURE/downloads"
    case "$url" in
      # Issue #454: the release page (redirect) first; WEB selects its recorded answer.
      https://github.com/*/releases/latest)
        case "$WEB" in
          redirect) printf '302 https://github.com/NeoTech/agent-swarm/releases/tag/v0.1.0' ;;
          other) printf '302 https://github.com/Other/repo/releases/tag/v9.9.9' ;;
          transport) exit 7 ;;
          *) printf '404 ' ;;
        esac ;;
      https://api.github.com/*/releases/latest)
        echo "$url" >> "$FIXTURE/api-calls"
        [ "$SCENARIO" != transport ] || exit 7
        printf '{"tag_name":"v0.1.0"}' > "$out"
        case "$SCENARIO" in
          source) code=404; extra= ;;
          api-error) code=500; extra= ;;
          rate-limit) code=403; extra='x-ratelimit-limit: 60\\r\\nx-ratelimit-remaining: 0\\r\\nx-ratelimit-reset: 1797110640\\r\\n' ;;
          too-many) code=429; extra='retry-after: 120\\r\\n' ;;
          forbidden) code=403; extra='x-ratelimit-remaining: 41\\r\\n' ;;
          *) code=200; extra= ;;
        esac
        printf "HTTP/2 $code\\r\\n\${extra}\\r\\n" > "$headers"
        printf "$code" ;;
      */SHA256SUMS)
        printf '%s' "$out" > "$FIXTURE/staged"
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
    [ "$SCENARIO" != attestation ]
    # Issue #649: gh compares --cert-identity with the identity in the certificate.
    signed=https://github.com/NeoTech/agent-swarm/.github/workflows/release.yml@refs/tags/v0.1.0
    [ "$SCENARIO" != other-tag ] || signed=\${signed%v0.1.0}v0.0.9
    while [ "$#" -gt 0 ]; do
      if [ "$1" = --cert-identity ]; then
        echo "$2" >> "$FIXTURE/identities"
        [ "$2" = "$signed" ]
      fi
      shift
    done ;;
esac
`;

/**
 * Run the installer with stub tools in a new folder; `check` gets the result, the destination and the folder.
 * With `piped`, `sh` reads that text from stdin, as in `curl | sh`.
 */
function withInstaller(scenario, args, check, web = "none", piped = undefined) {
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
    const script = piped === undefined ? [installer] : ["-s", "--"];
    const result = spawnSync("sh", [...script, ...args(destination)], {
      input: piped,
      env: { ...process.env, HOME: folder, PATH: `${bin}:${process.env.PATH}`, FIXTURE: folder, SCENARIO: scenario, WEB: web },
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

test("installer: the download is staged next to the destination and the stage is removed", () => {
  withInstaller("release", (destination) => ["v0.1.0", destination], (result, destination, folder) => {
    assert.equal(result.status, 0, result.stderr);
    const staged = readFileSync(join(folder, "staged"), "utf8");
    assert.equal(dirname(dirname(staged)), dirname(destination));
    assert.deepEqual(readdirSync(dirname(destination)), ["coor"]);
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

// Issue #649: the signature is for the release tag of the command.
for (const kind of ["cli", "update"]) {
  test(`installer: the signature of another release is refused (${kind})`, () => {
    withInstaller("other-tag", (destination) => ["v0.1.0", destination, kind], (result, destination, folder) => {
      assert.notEqual(result.status, 0);
      assert.equal(existsSync(destination), false);
      assert.equal(
        readFileSync(join(folder, "identities"), "utf8"),
        "https://github.com/NeoTech/agent-swarm/.github/workflows/release.yml@refs/tags/v0.1.0\n",
      );
    });
  });
}

test("installer: the Windows script checks the same identity", () => {
  const script = readFileSync(resolve("scripts/install.ps1"), "utf8");
  const calls = script.match(/^.*& gh attestation verify.*$/gm);
  assert.equal(calls.length, 1);
  assert.ok(
    calls[0].includes(
      '--cert-identity "https://github.com/$repository/.github/workflows/release.yml@refs/tags/$Tag"',
    ),
  );
});

// Issue #649: a piped script that is not complete does nothing.
test("installer: a script that is not complete does nothing", () => {
  const script = readFileSync(installer, "utf8").trimEnd();
  const args = (destination) => ["v0.1.0", destination];
  withInstaller("release", args, (result, destination) => {
    assert.equal(result.status, 0, result.stderr);
    assert.equal(existsSync(destination), true);
  }, "none", script);
  // Each line end, and each character of the last two lines.
  const cuts = [...script.matchAll(/\n/g)].map((match) => match.index);
  for (let cut = cuts.at(-2); cut < script.length; cut += 1) cuts.push(cut);
  for (const cut of cuts) {
    withInstaller("release", args, (result, destination, folder) => {
      const where = `cut at ${cut}: ${result.stdout}`;
      assert.equal(existsSync(join(folder, "destination")), false, where);
      assert.equal(existsSync(join(folder, "downloads")), false, where);
      assert.equal(result.stdout, "", where);
    }, "none", script.slice(0, cut));
  }
});

test("installer: the Windows script has only its parameters, one function and the call", () => {
  const script = readFileSync(resolve("scripts/install.ps1"), "utf8").replaceAll("\r\n", "\n");
  const start = script.indexOf("\nfunction Install-Coor {\n");
  assert.match(script.slice(0, start), /^#.*\nparam\(\n[^]*\n\)\n(#.*\n?)*$/);
  assert.ok(script.endsWith("\n}\n}\n\nInstall-Coor\n"));
});

// Issue #454: the release page redirect is the first source; the rate-limited API is the second.
test("installer: the redirect of the release page gives the latest tag and the API is not asked", () => {
  withInstaller("rate-limit", (destination) => ["latest", destination], (result, destination, folder) => {
    assert.equal(result.status, 0, result.stderr);
    assert.equal(readFileSync(destination, "utf8"), binary);
    assert.equal(existsSync(join(folder, "api-calls")), false);
    assert.doesNotMatch(result.stderr, /rate limit|Note: the release page/);
  }, "redirect");
});

for (const web of ["other", "transport", "none"]) {
  test(`installer: no tag from the release page (${web}) falls back to the API`, () => {
    withInstaller("release", (destination) => ["latest", destination], (result, destination, folder) => {
      assert.equal(result.status, 0, result.stderr);
      assert.equal(readFileSync(destination, "utf8"), binary);
      assert.equal(existsSync(join(folder, "api-calls")), true);
      assert.match(result.stderr, /Note: the release page gave no release tag/);
    }, web);
  });
}

test("installer: a rate limit names the limit, the reset time and --to", () => {
  withInstaller("rate-limit", (destination) => ["latest", destination], (result, destination) => {
    assert.equal(result.status, 1);
    assert.equal(existsSync(destination), false);
    assert.match(result.stderr, /GitHub API rate limit is reached \(HTTP 403/);
    assert.match(result.stderr, /It resets at 2026-12-12T21:24:00Z\./);
    assert.match(result.stderr, /coor self-update --to vX\.Y\.Z/);
    assert.doesNotMatch(result.stderr, /Cannot find the latest release/);
  });
});

test("installer: a 429 with a wait time is a rate limit", () => {
  withInstaller("too-many", (destination) => ["latest", destination], (result) => {
    assert.equal(result.status, 1);
    assert.match(result.stderr, /rate limit is reached \(HTTP 429/);
    assert.match(result.stderr, /It resets at \d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ\./);
  });
});

test("installer: a 403 with requests left is no rate limit", () => {
  withInstaller("forbidden", (destination) => ["latest", destination], (result) => {
    assert.equal(result.status, 1);
    assert.doesNotMatch(result.stderr, /rate limit/);
    assert.match(result.stderr, /Cannot find the latest release \(HTTP 403\)/);
  });
});
