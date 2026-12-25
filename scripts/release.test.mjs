// Local release installer checks based on GitHub Releases assets and SHA-256 (docs.github.com).
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { execFileSync, spawnSync } from "node:child_process";
import {
  mkdtempSync,
  mkdirSync,
  writeFileSync,
  readFileSync,
  readdirSync,
  rmSync,
  symlinkSync,
  existsSync,
  copyFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { test } from "node:test";

const installer = resolve("scripts/install.sh");
function fixture({
  badHash = false,
  badAttestation = false,
  gh = true,
  worker = false,
  unsafeLink = false,
  duplicateChecksum = false,
} = {}) {
  const root = mkdtempSync(join(tmpdir(), "coor-release-test-"));
  const bin = join(root, "bin");
  mkdirSync(bin);
  for (const tool of [
    "bash",
    "sh",
    "grep",
    "uname",
    "sed",
    "mktemp",
    "rm",
    "awk",
    "sha256sum",
    "dirname",
    "cp",
    "chmod",
    "mv",
    "mkdir",
    "tar",
    "gzip",
  ]) {
    symlinkSync(
      execFileSync("which", [tool], { encoding: "utf8" }).trim(),
      join(bin, tool),
    );
  }
  const platform = `${execFileSync("uname", ["-s"], { encoding: "utf8" }).trim()}:${execFileSync("uname", ["-m"], { encoding: "utf8" }).trim()}`;
  const target = {
    "Linux:x86_64": "x86_64-unknown-linux-gnu",
    "Linux:aarch64": "aarch64-unknown-linux-gnu",
    "Darwin:arm64": "aarch64-apple-darwin",
    "Darwin:x86_64": "x86_64-apple-darwin",
  }[platform];
  const asset = worker ? "coor-worker-v0.1.0.tar.gz" : `coor-v0.1.0-${target}`;
  let payload = Buffer.from("checked release payload\n");
  if (worker) {
    mkdirSync(join(root, "build"));
    writeFileSync(join(root, "build/index.js"), "// test Worker\n");
    writeFileSync(join(root, "build/version.json"), '{"version":"0.1.0"}\n');
    if (unsafeLink) symlinkSync("../../outside", join(root, "build/link.js"));
    execFileSync("tar", [
      "-czf",
      join(root, "bundle.tar.gz"),
      "-C",
      join(root, "build"),
      ".",
    ]);
    payload = readFileSync(join(root, "bundle.tar.gz"));
  }
  writeFileSync(join(root, "payload"), payload);
  const hash = badHash
    ? "0".repeat(64)
    : createHash("sha256").update(payload).digest("hex");
  writeFileSync(
    join(root, "checksums"),
    `${hash}  ${asset}\n`.repeat(duplicateChecksum ? 2 : 1),
  );
  writeFileSync(
    join(bin, "curl"),
    `#!/bin/bash
set -eu
out=
for ((i=1; i<=$#; i++)); do
  if [ "\${!i}" = --output ]; then j=$((i+1)); out="\${!j}"; fi
done
url="\${!#}"
case "$url" in
  */latest)
    printf '{"tag_name":"v0.1.0"}\\n' > "$out"
    printf 200 ;;
  */SHA256SUMS) cp "$FIXTURE/checksums" "$out" ;;
  */${asset}) cp "$FIXTURE/payload" "$out" ;;
  *) exit 99 ;;
esac
`,
    { mode: 0o755 },
  );
  if (gh)
    writeFileSync(
      join(bin, "gh"),
      // `gh attestation --help` succeeds (a gh new enough to verify); only the verify step can fail
      `#!/bin/bash\n[ "$1 \${2:-}" = "attestation --help" ] && exit 0\nexit ${badAttestation ? 1 : 0}\n`,
      { mode: 0o755 },
    );
  return {
    root,
    bin,
    payload,
    run(tag = "v0.1.0") {
      return spawnSync(
        "/bin/sh",
        [installer, tag, join(root, "installed"), worker ? "worker" : "cli"],
        {
          env: { PATH: bin, HOME: join(root, "home"), FIXTURE: root },
          encoding: "utf8",
        },
      );
    },
  };
}
for (const scenario of [
  { name: "verified binary", options: {}, success: true },
  { name: "checksum refusal", options: { badHash: true }, success: false },
  {
    name: "attestation refusal",
    options: { badAttestation: true },
    success: false,
  },
  { name: "checksum only without gh", options: { gh: false }, success: true },
  { name: "verified Worker", options: { worker: true }, success: true },
  {
    name: "Worker links are refused",
    options: { worker: true, unsafeLink: true },
    success: false,
  },
  {
    name: "duplicate checksums are refused",
    options: { duplicateChecksum: true },
    success: false,
  },
]) {
  test(scenario.name, () => {
    const f = fixture(scenario.options);
    try {
      if (!scenario.options.worker)
        writeFileSync(join(f.root, "installed"), "old binary\n");
      const result = f.run();
      assert.equal(result.status === 0, scenario.success, result.stderr);
      if (scenario.options.worker)
        assert.equal(
          existsSync(join(f.root, "installed/version.json")),
          scenario.success,
        );
      else
        assert.deepEqual(
          readFileSync(join(f.root, "installed")),
          scenario.success ? f.payload : Buffer.from("old binary\n"),
        );
      if (scenario.options.gh === false)
        assert.match(result.stderr, /Only the SHA-256 checksum/);
    } finally {
      rmSync(f.root, { recursive: true, force: true });
    }
  });
}
test("latest selects a stable release; invalid tags fail before download", () => {
  const f = fixture();
  try {
    assert.equal(f.run("latest").status, 0);
    for (const tag of ["v01.2.3", "v1.2.3/../bad", "v1.2.3-rc.1"])
      assert.notEqual(f.run(tag).status, 0);
  } finally {
    rmSync(f.root, { recursive: true, force: true });
  }
});

test("self-update replaces a copy only after verification and refuses a downgrade", () => {
  const binary = resolve("target/debug/coor");
  assert.ok(existsSync(binary), "build coor before this test");
  const f = fixture();
  try {
    const executable = join(f.root, "coor");
    copyFileSync(binary, executable);
    // The staging folder is next to the program: no temporary folder is necessary.
    const env = {
      PATH: f.bin,
      HOME: join(f.root, "home"),
      FIXTURE: f.root,
      TMPDIR: join(f.root, "absent"),
    };
    const before = readFileSync(executable);
    const refused = spawnSync(executable, ["self-update", "--to", "v0.0.0"], {
      env,
      encoding: "utf8",
    });
    assert.notEqual(refused.status, 0);
    assert.match(refused.stderr, /downgrade/);
    assert.deepEqual(readFileSync(executable), before);
    const installed = spawnSync(
      executable,
      ["self-update", "--to", "v0.1.0", "--force"],
      { env, encoding: "utf8" },
    );
    assert.equal(installed.status, 0, installed.stderr);
    assert.deepEqual(readFileSync(executable), f.payload);
    // Issue #416: an update says only "Updated coor X -> Y", not the first-install hints.
    assert.match(installed.stdout, /^Updated coor \S+ -> 0\.1\.0\n$/);
    assert.doesNotMatch(installed.stdout + installed.stderr, /to PATH|coor join/);
  } finally {
    rmSync(f.root, { recursive: true, force: true });
  }
});

test("install --release verifies a Worker before a Cloudflare dry run", () => {
  const f = fixture({ worker: true });
  try {
    const home = join(f.root, "home");
    mkdirSync(home, { mode: 0o700 });
    const fake = `test-${randomBytes(32).toString("hex")}`;
    writeFileSync(
      join(home, "cloudflare.json"),
      JSON.stringify([
        {
          name: "test",
          account_id: "0".repeat(32),
          api_token: fake,
        },
      ]),
      { mode: 0o600 },
    );
    const result = spawnSync(
      resolve("target/debug/coor"),
      ["install", "--release", "v0.1.0", "--dry-run", "--force"],
      {
        env: {
          PATH: f.bin,
          HOME: home,
          COOR_HOME: home,
          COOR_CF_API_URL: "http://127.0.0.1:1",
          FIXTURE: f.root,
          TMPDIR: join(f.root, "absent"),
        },
        encoding: "utf8",
      },
    );
    assert.equal(
      (result.stdout + result.stderr).includes(fake),
      false,
      "output must not include the generated credential",
    );
    assert.equal(result.status, 0, result.stderr);
    assert.match(result.stdout, /would upload 1 modules/);
    assert.match(result.stdout, /dry run: no call is made/);
    assert.deepEqual(readdirSync(home), ["cloudflare.json"]);
  } finally {
    rmSync(f.root, { recursive: true, force: true });
  }
});
