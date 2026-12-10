// Tests of the edge refusal of GitHub runner secrets (NeoTech/agent-swarm#304, stage 2, condition C7; worker/src/github_secrets.ts, token_rules.ts): a PEM private key header, the registration token form and an encoded JIT config are refused in each stored client text, and no part of them is in an answer or a log line. Every secret here is a fake made at run time; node:sqlite units and local Miniflare only.

import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { test } from "node:test";
import { holdsJitConfig } from "../dist/github_secrets.js";
import { MessageLog } from "../dist/log.js";
import { holdsToken, isReason, scrubTokens } from "../dist/token_rules.js";
import { release, replay, send, startBroker, take } from "./support/broker.mjs";
import { storage } from "./support/sqlite.mjs";

const b64 = (text) => Buffer.from(text, "utf8").toString("base64");
const b64url = (text) => Buffer.from(text, "utf8").toString("base64url");

/** A fake PEM header. The parts are joined at run time, so no file holds the full form. */
const pem = (label) => `${"-".repeat(5)}BEGIN ${label}${"-".repeat(5)}`;
const PEM_LABELS = ["PRIVATE KEY", "ENCRYPTED PRIVATE KEY", "RSA PRIVATE KEY", "EC PRIVATE KEY", "OPENSSH PRIVATE KEY"];

/** A fake registration token: 29 characters of A-Z and 0-9, with at least one letter and one digit. */
function fakeRegistrationToken() {
  const alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
  const body = [...randomBytes(27)].map((byte) => alphabet[byte % alphabet.length]).join("");
  return `A${body}7`;
}

/** A fake JIT config in the form of stage 1 on #304: base64 of a JSON object of runner files. No key is real. */
function fakeJitJson() {
  return JSON.stringify({
    ".runner": b64(JSON.stringify({ agentId: 1, agentName: "fake", poolId: 1 })),
    ".credentials": b64(JSON.stringify({ scheme: "OAuth", data: { clientId: "fake" } })),
    ".credentials_rsaparams": b64(JSON.stringify({ d: "fake", modulus: "fake" })),
  });
}
const fakeJitConfig = () => b64(fakeJitJson());

test("a PEM private key header is refused, a public key or a certificate is not", () => {
  for (const label of PEM_LABELS) {
    assert.ok(holdsToken(`key:\n${pem(label)}\nMIIE...`), label);
    assert.ok(!isReason(`leak ${pem(label)}`), label);
    assert.ok(!scrubTokens(`x ${pem(label)} y`).includes("BEGIN"), label);
  }
  for (const label of ["PUBLIC KEY", "CERTIFICATE", "OPENSSH PUBLIC KEY"]) assert.ok(!holdsToken(pem(label)), label);
  assert.ok(!holdsToken("the broker refuses a PEM private key"));
});

test("the registration token form is refused, and near forms are not", () => {
  for (let i = 0; i < 50; i++) {
    const token = fakeRegistrationToken();
    assert.ok(holdsToken(token));
    assert.ok(holdsToken(`config.sh --token ${token} --ephemeral`));
    assert.ok(holdsToken(`{"token":"${token}"}`));
    assert.ok(!isReason(`token ${token}`));
    assert.equal(scrubTokens(`a ${token} b`), "a <token> b");
  }
  const token = fakeRegistrationToken();
  const near = [
    token.slice(1), // 28 characters
    `${token}B`, // 30 characters
    `x${token}`, // part of a longer word
    token.toLowerCase(),
    "A".repeat(29), // no digit
    "1".repeat(29), // no letter
    "3081F9DA7C2E4B5A9D0E1F2A3B4C5D6E7F8A9B0C", // 40: an upper-case commit id
    "ISSUE-304 RUNNER-ENROLMENT STAGE 2",
  ];
  for (const text of near) assert.ok(!holdsToken(text), text);
});

test("a GitHub token of each prefix is still refused", () => {
  for (const prefix of ["ghs_", "ghp_", "gho_", "ghu_", "ghr_", "github_pat_"])
    assert.ok(holdsToken(`x ${prefix}${randomBytes(18).toString("hex")} y`), prefix);
});

test("an encoded JIT config is refused in each encoding and position", () => {
  const json = fakeJitJson();
  const forms = {
    base64: b64(json),
    base64url: b64url(json),
    "no padding": b64(json).replace(/=+$/, ""),
    "wrapped at 76": b64(json).replace(/.{76}/g, "$&\n"),
    "decoded JSON": json,
    "pretty JSON": JSON.stringify(JSON.parse(json), null, 2),
  };
  for (const [name, form] of Object.entries(forms)) {
    assert.ok(holdsJitConfig(form), name);
    assert.ok(holdsToken(`runner config: ${form} end`), name);
  }
  // A word of base64 characters before the config moves the 4-character groups.
  for (const prefix of ["", "a", "ab", "abc", "abcd", "jitconfig "])
    assert.ok(holdsToken(`${prefix}${b64(json)}`), prefix);
});

/** The base64 of the fake config, cut in two at a 4-character group between the two keys. */
function cutConfig() {
  const json = fakeJitJson();
  const text = b64(json);
  const at = Math.floor(json.indexOf('".credentials"') / 3) * 4 - 4;
  return [text.slice(0, at), text.slice(at)];
}

test("a JIT config that another character cuts into parts is refused (review of stage 2)", () => {
  const [head, tail] = cutConfig();
  for (const cut of ['"', "\\", "|", ".", ",", "*", "\u00a0", "\v", "\u2028", "\ufeff"])
    assert.ok(holdsToken(`${head}${cut}${tail}`), JSON.stringify(cut));
  assert.ok(holdsToken(`> ${head}\n> ${tail}\n`), "markdown quote");
  assert.ok(!holdsToken(`${head}`), "one part alone has only one key");
});

test("a very long run of base64 characters gives an answer and does not throw", () => {
  assert.equal(holdsToken("A".repeat(8_000_000)), false);
  assert.equal(holdsJitConfig(`${"a".repeat(4_000_001)} ${fakeJitConfig()}`), true);
});

test("other base64 and text that names the JIT files are not refused", () => {
  assert.ok(!holdsJitConfig(b64(JSON.stringify({ runner: "x", credentials: "y" }))));
  assert.ok(!holdsJitConfig(b64(JSON.stringify({ ".runner": "x" }))));
  assert.ok(!holdsJitConfig("the runner writes the files .runner and .credentials to its root directory"));
  assert.ok(!holdsJitConfig('the keys ".runner" and ".credentials" are in the config'));
  for (let i = 0; i < 20; i++) assert.ok(!holdsToken(randomBytes(4096).toString("base64")));
  assert.ok(!holdsToken("issue:304 · branch issue/304-edge-refusal · sha 3081f9d0c4b2a1e5"));
});

test("the message log refuses to store each form from a path that the Worker does not check", () => {
  const log = new MessageLog(storage());
  for (const body of [pem("PRIVATE KEY"), fakeRegistrationToken(), fakeJitConfig()])
    assert.throws(
      () =>
        log.append(
          { channel: "NeoTech/Camcraft", from: "agent-a", to: "all", body, nonce: null },
          Date.UTC(2026, 11, 10),
        ),
      /token form/,
    );
});

test("the broker refuses each form in a message, a module, a branch and a reason, and logs no part of it", async (t) => {
  const lines = [];
  const collect = (stream) => stream.on("data", (chunk) => lines.push(String(chunk)));
  const mf = await startBroker({
    stdio: (out, err) => {
      collect(out);
      collect(err);
    },
  });
  t.after(() => mf.dispose());
  const secrets = {
    pem: `${pem("RSA PRIVATE KEY")}\nMIIEfake`,
    registration: fakeRegistrationToken(),
    jit: fakeJitConfig(),
  };

  for (const [name, secret] of Object.entries(secrets)) {
    const answer = await send(mf, { body: `runner for m5-worker-2: ${secret}` });
    assert.equal(answer.status, 400, name);
    const text = await answer.text();
    assert.match(text, /bad_request/, name);
    assert.ok(!text.includes(secret.slice(0, 16)), name);

    const direct = await send(mf, { body: secret, to: "m5-worker-2" });
    assert.equal(direct.status, 400, `${name}: direct message`);
    await direct.text();
  }
  const log = await replay(mf);
  assert.equal(log.status, 200);
  assert.ok(log.body.messages.every((m) => !Object.values(secrets).some((s) => m.body.includes(s.slice(0, 16)))));

  const channel = await mf.dispatchFetch(`http://localhost/v1/channels/NeoTech/${secrets.registration}/messages`, {
    headers: { Authorization: "Bearer dev:m5-worker-1" },
  });
  assert.equal(channel.status, 400, "channel name");
  assert.ok(!(await channel.text()).includes(secrets.registration), "channel name: answer");

  const module = await take(mf, "m5-worker-1", { key: "issue:9", kind: "work", modules: [secrets.registration] });
  assert.equal(module.status, 400, "module");
  const branch = await take(mf, "m5-worker-1", {
    key: "issue:9",
    kind: "work",
    branch: `issue/9-${secrets.registration}`,
  });
  assert.equal(branch.status, 400, "branch");

  assert.equal((await take(mf, "m5-worker-1", { key: "issue:9", kind: "work" })).status, 201);
  for (const [name, secret] of Object.entries({ pem: pem("PRIVATE KEY"), registration: secrets.registration })) {
    const forced = await release(mf, "m5-coordinator", "issue:9", { reason: `stuck ${secret}` });
    assert.equal(forced.status, 400, `reason: ${name}`);
  }

  const all = lines.join("");
  for (const [name, secret] of Object.entries(secrets)) assert.ok(!all.includes(secret.slice(0, 16)), `log: ${name}`);
});
