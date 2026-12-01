// Multiple web logins and per-user identity from issue #113; generated credentials and local Miniflare only.
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { readFile } from "node:fs/promises";
import { test } from "node:test";
import { webCredential } from "../dist/web_console.js";
import { BASE, startBroker } from "./support/broker.mjs";
import { issueToken, newAdminSecret } from "./support/tokens.mjs";

const page = "https://localhost/console";
const channel = BASE.replace("http:", "https:");
const password = () => randomBytes(32).toString("base64url");
const entry = (user, value) => `${user}:${createHash("sha256").update(value).digest("hex")}`;
const headers = (user, value) => ({ Authorization: `Basic ${Buffer.from(`${user}:${value}`).toString("base64")}` });
const request = (user, value) => new Request(page, { headers: headers(user, value) });

test("two full users send with separate identities, retry keys and audit actors", async (t) => {
  const first = password(),
    second = password(),
    admin = newAdminSecret();
  const bindings = {
    COOR_ADMIN_SECRET: admin,
    COOR_WEB_CONSOLE_AUTH: `${entry("first", first)}\n${entry("second", second)}`,
  };
  const mf = await startBroker({ devAuth: false, bindings });
  t.after(() => mf.dispose());
  const auditor = await issueToken(mf, admin, "auditor", "admin");
  const schema = JSON.parse(await readFile(new URL("../../schema/message.schema.json", import.meta.url), "utf8"));
  for (const [user, value] of [
    ["first", first],
    ["second", second],
  ]) {
    assert.equal((await mf.dispatchFetch(page, { headers: headers(user, value) })).status, 200);
    const send = () =>
      mf.dispatchFetch(`${channel}/messages`, {
        method: "POST",
        headers: { ...headers(user, value), "Content-Type": "application/json" },
        body: JSON.stringify({ to: "worker-one", kind: "msg", body: "Check the build.", nonce: "shared-retry-key" }),
      });
    const sent = await send();
    assert.equal(sent.status, 201);
    const message = await sent.json();
    assert.equal(message.from, `web-console:${user}`);
    assert.match(message.from, new RegExp(schema.properties.from.pattern));
    const retry = await send();
    assert.equal(retry.status, 200);
    assert.equal((await retry.json()).seq, message.seq);
  }
  const snapshot = await (
    await mf.dispatchFetch(`${channel}/console?after=0`, { headers: headers("first", first) })
  ).json();
  assert.deepEqual(
    snapshot.messages.map((message) => message.from),
    ["web-console:first", "web-console:second"],
  );
  const audit = await (
    await mf.dispatchFetch(`${channel}/audit`, { headers: { Authorization: `Bearer ${auditor.token}` } })
  ).json();
  assert.deepEqual(
    audit.entries
      .filter((item) => item.what === "console_message")
      .map((item) => item.who)
      .sort(),
    ["web-console:first", "web-console:second"],
  );
});

test("two read-only users authenticate from a CRLF secret and cannot send", async (t) => {
  const first = password(),
    second = password();
  const mf = await startBroker({
    devAuth: false,
    bindings: { COOR_WEB_CONSOLE_VIEW: `\r\n${entry("first", first)}\r\n${entry("second", second)}\r\n` },
  });
  t.after(() => mf.dispose());
  for (const [user, value] of [
    ["first", first],
    ["second", second],
  ]) {
    const answer = await mf.dispatchFetch(page, { headers: headers(user, value) });
    assert.equal(answer.status, 200);
    assert.doesNotMatch(await answer.text(), /<textarea/);
    assert.equal(
      (await mf.dispatchFetch(`${channel}/messages`, { method: "POST", headers: headers(user, value), body: "{}" }))
        .status,
      403,
    );
  }
});

test("a name in both secrets is read-only even with different passwords", async () => {
  const full = password(),
    view = password();
  const env = { COOR_WEB_CONSOLE_AUTH: entry("shared", full), COOR_WEB_CONSOLE_VIEW: entry("shared", view) };
  for (const value of [full, view]) {
    assert.deepEqual(await webCredential(request("shared", value), env), {
      kind: "web",
      user: "shared",
      writable: false,
    });
  }
  assert.equal((await webCredential(request("shared", password()), env)).status, 401);
});

test("removing one login refuses its old password and keeps the other login", async () => {
  const first = password(),
    second = password();
  const env = { COOR_WEB_CONSOLE_AUTH: `${entry("first", first)}\n${entry("second", second)}` };
  assert.equal((await webCredential(request("first", first), env)).writable, true);
  env.COOR_WEB_CONSOLE_AUTH = entry("second", second);
  assert.equal((await webCredential(request("first", first), env)).status, 401);
  assert.equal((await webCredential(request("second", second), env)).writable, true);
});

test("malformed lines cannot authenticate or hide a later valid login", async () => {
  const value = password();
  const env = { COOR_WEB_CONSOLE_AUTH: `bad:invalid\n${entry("operator", value)}:extra\n${entry("valid", value)}\n` };
  assert.equal((await webCredential(request("operator", value), env)).status, 401);
  assert.equal((await webCredential(request("valid", value), env)).writable, true);
});

test("a send cannot contain one credential line from a multi-line secret", async (t) => {
  const first = password(),
    second = password();
  const bindings = { COOR_WEB_CONSOLE_AUTH: `${entry("first", first)}\n${entry("second", second)}` };
  const mf = await startBroker({ devAuth: false, bindings });
  t.after(() => mf.dispose());
  for (const body of bindings.COOR_WEB_CONSOLE_AUTH.split("\n")) {
    const answer = await mf.dispatchFetch(`${channel}/messages`, {
      method: "POST",
      headers: { ...headers("first", first), "Content-Type": "application/json" },
      body: JSON.stringify({ to: "all", body, nonce: "secret-line-check" }),
    });
    assert.equal(answer.status, 400);
    assert.ok(!(await answer.text()).includes(body), "refusal cannot repeat a credential");
  }
});
