// Web console Basic authentication checks from RFC 7617 and issue #105; local Miniflare with generated credentials only.
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { test } from "node:test";
import { BASE, startBroker, take } from "./support/broker.mjs";
import { issueToken, newAdminSecret } from "./support/tokens.mjs";

const channel = BASE.replace("http:", "https:");
const page = "https://localhost/console";
const password = () => randomBytes(32).toString("base64url");
const basic = (user, value) => ({ Authorization: `Basic ${Buffer.from(`${user}:${value}`).toString("base64")}` });
const secret = (user, value) => `${user}:${createHash("sha256").update(value).digest("hex")}`;

async function setup(t, mode = "both") {
  const full = password(),
    view = password(),
    admin = newAdminSecret();
  const bindings = { COOR_ADMIN_SECRET: admin };
  if (mode === "both" || mode === "full") bindings.COOR_WEB_CONSOLE_AUTH = secret("operator", full);
  if (mode === "both" || mode === "view") bindings.COOR_WEB_CONSOLE_VIEW = secret("observer", view);
  const lines = [];
  const mf = await startBroker({
    devAuth: false,
    bindings,
    stdio: (out, err) => {
      for (const stream of [out, err]) stream.on("data", (chunk) => lines.push(String(chunk)));
    },
  });
  t.after(() => mf.dispose());
  const call = (path, role = "full", body, options = {}) =>
    mf.dispatchFetch(path.startsWith("http") ? path : `${channel}/${path}`, {
      method: body === undefined ? "GET" : "POST",
      headers: {
        ...basic(role === "full" ? "operator" : "observer", role === "full" ? full : view),
        ...(body === undefined ? {} : { "Content-Type": "application/json" }),
      },
      ...(body === undefined ? {} : { body: JSON.stringify(body) }),
      ...options,
    });
  return { mf, full, view, admin, bindings, lines, call };
}
const message = (nonce = "web-test-send") => ({ to: "worker-one", kind: "msg", body: "Check the build.", nonce });

test("web console is absent without configured secrets", async (t) => {
  const { call } = await setup(t, "none");
  assert.equal((await call(page)).status, 404);
  assert.equal((await call("console?after=0")).status, 401);
  assert.equal((await call("messages", "full", message())).status, 401);
});

test("web console challenges absent, wrong and malformed Basic credentials", async (t) => {
  const { mf, call } = await setup(t);
  for (const Authorization of [
    undefined,
    "Basic !!!",
    "Basic " + Buffer.from("operator").toString("base64"),
    basic("operator", password()).Authorization,
    basic("unknown", password()).Authorization,
  ]) {
    const answer = await mf.dispatchFetch(page, { headers: Authorization === undefined ? {} : { Authorization } });
    assert.equal(answer.status, 401);
    assert.match(answer.headers.get("WWW-Authenticate") ?? "", /^Basic /i);
    assert.equal(answer.headers.get("Cache-Control"), "no-store");
  }
  assert.equal(
    (await call("console?after=0", "full", undefined, { headers: basic("operator", password()) })).status,
    401,
  );
  assert.ok((await call(page.replace("https:", "http:"))).status >= 400, "Basic auth requires HTTPS");
  assert.ok((await call(channel.replace("https:", "http:") + "/console?after=0")).status >= 400);
});

test("each web secret alone serves the page and the console snapshot", async (t) => {
  for (const mode of ["full", "view"]) {
    const { call, full, view, bindings } = await setup(t, mode);
    const answer = await call(page, mode);
    assert.equal(answer.status, 200);
    assert.match(answer.headers.get("Content-Type") ?? "", /text\/html/);
    assert.equal(answer.headers.get("Cache-Control"), "no-store");
    assert.match(answer.headers.get("Content-Security-Policy"), /connect-src 'self';/);
    const html = await answer.text();
    assert.match(html, /fleet/i);
    for (const value of [full, view, ...Object.values(bindings)])
      assert.ok(!html.includes(value), "page cannot contain credentials");
    const data = await call("console?after=0", mode);
    assert.equal(data.status, 200);
    assert.equal(data.headers.get("Cache-Control"), "no-store");
    const snapshot = await data.json();
    for (const key of ["agents", "leases", "messages", "broker_time"]) assert.ok(Object.hasOwn(snapshot, key));
    if (mode === "view") assert.equal((await call("messages", mode, message())).status, 403);
    else assert.equal((await call("messages", mode, message())).status, 201);
  }
});

test("read-only web users cannot send or change broker state", async (t) => {
  const { call } = await setup(t);
  assert.equal((await call("messages", "view", message())).status, 403);
  const before = await (await call("console?after=0", "view")).json();
  for (const role of ["full", "view"]) {
    for (const [path, body] of [
      ["leases", { key: "issue:105", kind: "work", modules: [] }],
      ["heartbeat", {}],
      ["queue", { op: "enqueue", kind: "review", pr: 105, head: "a".repeat(40), base: "main", host: "web-test" }],
      ["tokens", { agent: "created", role: "reader" }],
      ["login/config", { login: "off" }],
    ]) {
      const answer = await call(path, role, body);
      assert.ok(answer.status >= 400 && answer.status < 500, `${path} must refuse web credentials`);
    }
  }
  const after = await (await call("console?after=0", "view")).json();
  assert.equal(after.last_seq, before.last_seq);
  assert.deepEqual(after.messages, []);
});

test("web console messages use the server identity, are audited once, and reuse the fleet snapshot", async (t) => {
  const { mf, call, admin, full, view, bindings, lines } = await setup(t);
  const worker = await issueToken(mf, admin, "worker-one", "worker");
  const auditor = await issueToken(mf, admin, "auditor", "admin");
  const taken = await take(mf, "worker-one", { key: "issue:105", kind: "work", modules: [] }, { token: worker.token });
  assert.equal(taken.status, 201);
  const sent = await call("messages", "full", message());
  assert.equal(sent.status, 201);
  const saved = await sent.json();
  assert.equal(saved.from, "web-console-operator");
  const retry = await call("messages", "full", message());
  assert.equal(retry.status, 200);
  assert.equal((await retry.json()).seq, saved.seq);
  const spoof = await call("messages", "full", { ...message("spoof-test"), from: "worker-one" });
  assert.equal(spoof.status, 400);
  const snapshot = await (await call("console?after=0", "view")).json();
  assert.ok(snapshot.agents.some((agent) => agent.agent_id === "worker-one" && agent.last_seen));
  assert.ok(snapshot.leases.some((lease) => lease.key === "issue:105"));
  assert.ok(snapshot.messages.some((entry) => entry.seq === saved.seq));
  const audit = await (
    await mf.dispatchFetch(`${channel}/audit`, { headers: { Authorization: `Bearer ${auditor.token}` } })
  ).json();
  const entries = audit.entries.filter((entry) => entry.what === "console_message");
  assert.equal(entries.length, 1);
  assert.equal(entries[0].who, "web-console:operator");
  const observable = JSON.stringify({ snapshot, audit, lines: lines.join("") });
  for (const value of [full, view, worker.token, auditor.token, ...Object.values(bindings)])
    assert.ok(!observable.includes(value), "credentials cannot enter snapshots or audit");
});

test("web identity cannot be issued as an agent token", async (t) => {
  const { mf, admin } = await setup(t);
  for (const agent of ["web-console.operator", "web-console-operator"]) {
    const answer = await mf.dispatchFetch(`${channel}/tokens`, {
      method: "POST",
      headers: { Authorization: `Bearer ${admin}`, "Content-Type": "application/json" },
      body: JSON.stringify({ agent, role: "worker" }),
    });
    assert.equal(answer.status, 400);
  }
});

test("web fleet retries return a retained legacy sender message even at the broadcast limit", async (t) => {
  const { mf, call, admin } = await setup(t);
  const auditor = await issueToken(mf, admin, "auditor", "admin");
  const headers = { Authorization: `Bearer ${auditor.token}`, "Content-Type": "application/json" };
  const input = { ...message("legacy-retry"), to: "all" };
  const now = Date.now();
  const restored = await mf.dispatchFetch(`${channel}/backup/restore`, {
    method: "POST",
    headers,
    body: JSON.stringify({
      format: 1,
      channel: new URL(channel).pathname.split("/").slice(-2).join("/"),
      exported_ms: now,
      last_seq: 1,
      last_ts: now,
      purged_through: 0,
      messages: [
        {
          seq: 1,
          ts_ms: now,
          sender: "web-console:operator",
          recipient: input.to,
          body: input.body,
          nonce: input.nonce,
          kind: input.kind,
          extra: null,
        },
      ],
      leases: [],
    }),
  });
  assert.equal(restored.status, 200);
  const before = await (await call("console?after=0")).json();
  assert.equal(before.messages.length, 1);
  assert.equal(before.messages[0].from, "web-console:operator");

  const retry = await call("messages", "full", input);
  assert.equal(retry.status, 200);
  assert.deepEqual(await retry.json(), before.messages[0]);

  let created = 0;
  // Allow enough sends to reach the cap even if the minute changes during the test.
  for (; created <= 12; created++) {
    const sent = await call("messages", "full", { ...input, nonce: `new-broadcast-${created}` });
    if (sent.status === 429) break;
    assert.equal(sent.status, 201);
  }
  assert.ok(created >= 6 && created <= 12, "new broadcasts reached the rate limit");
  const limitedRetry = await call("messages", "full", input);
  assert.equal(limitedRetry.status, 200);
  assert.deepEqual(await limitedRetry.json(), before.messages[0]);
  const after = await (await call("console?after=0")).json();
  assert.equal(after.last_seq, 1 + created);
  const audit = await (await mf.dispatchFetch(`${channel}/audit`, { headers })).json();
  assert.equal(audit.entries.filter((entry) => entry.what === "console_message").length, created);
});

test("read-only sends are refused before body validation", async (t) => {
  const { call } = await setup(t);
  assert.equal((await call("messages", "view", { malformed: true })).status, 403);
  assert.equal((await call("messages", "view", undefined, { method: "POST", body: "not json" })).status, 403);
});

test("web page omits send controls for readers and confirms a fleet send", async (t) => {
  const { call } = await setup(t);
  const full = await (await call(page)).text();
  const view = await (await call(page, "view")).text();
  assert.match(full, /<textarea/);
  assert.match(full, /confirm\(/);
  assert.doesNotMatch(view, /<textarea/);
  assert.doesNotMatch(view, /id="submit"/);
  assert.doesNotMatch(full, /\.innerHTML\s*=/);
  assert.match(full, /\.textContent\s*=/);
});

test("web sends reject the login password and configured secret without logging them", async (t) => {
  const { call, full, bindings, lines } = await setup(t);
  for (const body of [full, bindings.COOR_WEB_CONSOLE_AUTH, bindings.COOR_WEB_CONSOLE_VIEW]) {
    const answer = await call("messages", "full", { ...message("secret-check"), body });
    assert.equal(answer.status, 400);
    assert.ok(!(await answer.text()).includes(body), "refusal cannot repeat a secret");
  }
  const snapshot = await (await call("console?after=0")).json();
  assert.deepEqual(snapshot.messages, []);
  const observable = JSON.stringify({ snapshot, lines: lines.join("") });
  for (const value of [full, ...Object.values(bindings)]) assert.ok(!observable.includes(value));
});

test("matching full and view credentials use read-only access", async (t) => {
  const value = password(),
    credential = secret("operator", value);
  const mf = await startBroker({
    devAuth: false,
    bindings: { COOR_WEB_CONSOLE_AUTH: credential, COOR_WEB_CONSOLE_VIEW: credential },
  });
  t.after(() => mf.dispose());
  const headers = basic("operator", value);
  const answer = await mf.dispatchFetch(page, { headers });
  assert.equal(answer.status, 200);
  assert.doesNotMatch(await answer.text(), /<textarea/);
  const sent = await mf.dispatchFetch(`${channel}/messages`, {
    method: "POST",
    headers: { ...headers, "Content-Type": "application/json" },
    body: JSON.stringify(message()),
  });
  assert.equal(sent.status, 403);
});

test("malformed web secrets cannot authenticate", async (t) => {
  const value = password();
  for (const credential of [secret("operator", value) + ":extra", "operator:invalid-hash"]) {
    const mf = await startBroker({ devAuth: false, bindings: { COOR_WEB_CONSOLE_AUTH: credential } });
    t.after(() => mf.dispose());
    const answer = await mf.dispatchFetch(page, { headers: basic("operator", value) });
    assert.equal(answer.status, 401);
  }
});

test("web fleet sends share the console limit and nonce retries do not consume it", async (t) => {
  const { call } = await setup(t);
  for (let i = 0; i < 6; i++) {
    const answer = await call("messages", "full", { ...message(`web-fleet-${i}`), to: "all" });
    assert.equal(answer.status, 201);
  }
  const retry = await call("messages", "full", { ...message("web-fleet-5"), to: "all" });
  assert.equal(retry.status, 200);
  const refused = await call("messages", "full", { ...message("web-fleet-6"), to: "all" });
  assert.equal(refused.status, 429);
  assert.ok(Number(refused.headers.get("Retry-After")) > 0);
  const snapshot = await (await call("console?after=0", "view")).json();
  assert.equal(snapshot.messages.length, 6);
});

test("web sends to one agent or a group have a limit for each login, and a retry stays free (#525)", async (t) => {
  const { mf, call, admin } = await setup(t);
  for (let i = 0; i < 60; i++) {
    const to = i % 2 === 0 ? "worker-one" : "group:worker";
    assert.equal((await call("messages", "full", { ...message(`web-direct-${i}`), to })).status, 201);
  }
  for (const to of ["worker-one", "worker-two", "group:worker", "all"]) {
    const refused = await call("messages", "full", { ...message("web-direct-over"), to });
    assert.equal(refused.status, 429, to);
    const wait = Number(refused.headers.get("Retry-After"));
    assert.ok(wait >= 1 && wait <= 60, `Retry-After ${wait}`);
    assert.equal((await refused.json()).error.code, "rate_limited");
  }
  assert.equal((await call("messages", "full", message("web-direct-0"))).status, 200);
  // The budget is for the login: an agent token still sends.
  const worker = await issueToken(mf, admin, "worker-one", "worker");
  const other = await mf.dispatchFetch(`${channel}/messages`, {
    method: "POST",
    headers: { Authorization: `Bearer ${worker.token}`, "Content-Type": "application/json" },
    body: JSON.stringify(message("agent-direct")),
  });
  assert.equal(other.status, 201);
  assert.equal((await (await call("console?after=0", "view")).json()).last_seq, 61);
});

test("explicit Seen stores one ack and all console readers receive it", async (t) => {
  const { call } = await setup(t);
  const original = await call("messages", "full", { ...message("person-message-131"), to: "all" });
  assert.equal(original.status, 201);
  const person = await original.json();
  assert.equal(person.human, true);
  const before = await (await call("console?after=0", "view")).json();
  assert.equal(before.messages.filter((entry) => entry.kind === "ack").length, 0);
  const input = { to: "all", kind: "ack", body: "", reply_to: person.seq, nonce: "seen-message-131" };
  assert.equal((await call("messages", "view", input)).status, 403);
  const sent = await call("messages", "full", input);
  assert.equal(sent.status, 201);
  const ack = await sent.json();
  assert.equal(ack.kind, "ack");
  assert.equal(ack.reply_to, person.seq);
  assert.equal(ack.from, "web-console-operator");
  const retried = await call("messages", "full", input);
  assert.equal(retried.status, 200);
  assert.equal((await retried.json()).seq, ack.seq);
  for (const role of ["full", "view"]) {
    const snapshot = await (await call("console?after=0", role)).json();
    const receipts = snapshot.messages.filter((entry) => entry.kind === "ack");
    assert.equal(receipts.length, 1);
    assert.equal(receipts[0].reply_to, person.seq);
    assert.equal(receipts[0].from, ack.from);
    // The inbox compares this field with the sender of new console messages.
    assert.equal(snapshot.viewer, role === "full" ? ack.from : "web-console-observer");
  }
});

test("message metadata rejects malformed acknowledgement targets and human markers", async (t) => {
  const { call } = await setup(t);
  for (const reply_to of [undefined, null, 0, -1, 1.5, "1", Number.MAX_SAFE_INTEGER + 1]) {
    const answer = await call("messages", "full", {
      to: "all",
      kind: "ack",
      body: "",
      nonce: "bad-ack-target-131",
      reply_to,
    });
    assert.equal(answer.status, 400);
  }
  assert.equal(
    (
      await call("messages", "full", {
        to: "all",
        kind: "ack",
        body: "",
        nonce: "unknown-target-131",
        reply_to: 500,
      })
    ).status,
    400,
  );
  for (const human of [null, "true", 1, {}]) {
    const answer = await call("messages", "full", { ...message("bad-human-131"), human });
    assert.equal(answer.status, 400);
  }
  const snapshot = await (await call("console?after=0")).json();
  assert.deepEqual(snapshot.messages, []);
});

test("agents can mark person text but cannot send Seen acknowledgements", async (t) => {
  const { mf, call, admin } = await setup(t);
  const worker = await issueToken(mf, admin, "worker-one", "worker");
  const send = (body) =>
    mf.dispatchFetch(`${channel}/messages`, {
      method: "POST",
      headers: { Authorization: `Bearer ${worker.token}`, "Content-Type": "application/json" },
      body: JSON.stringify(body),
    });
  const marked = await send({ to: "all", body: "A person wrote this text.", human: true, nonce: "human-marker-131" });
  assert.equal(marked.status, 201);
  const person = await marked.json();
  assert.equal(person.human, true);
  assert.equal(person.from, "worker-one");
  const refused = await send({ to: "all", kind: "ack", body: "", reply_to: person.seq, nonce: "agent-ack-131" });
  assert.equal(refused.status, 403);
  const snapshot = await (await call("console?after=0", "view")).json();
  assert.equal(snapshot.messages.length, 1);
  assert.equal(snapshot.messages[0].human, true);
  assert.equal(snapshot.messages[0].seq, person.seq);
});
