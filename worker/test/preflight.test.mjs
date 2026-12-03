// The preflight status route of NeoTech/agent-swarm#265 (docs/protocol.md, section 25); local Miniflare and a fake DOM only. No Cloudflare account.
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { test } from "node:test";
import { BASE, auth, newNonce, send, startBroker } from "./support/broker.mjs";
import { browser } from "./helpers/web_console_browser.mjs";
import { MAX_REASON, mergeHold, parseReport, preflightLine } from "../dist/preflight.js";
import { ROLES, permits } from "../dist/token_rules.js";

const report = (mf, agent, body, method = "POST") =>
  mf.dispatchFetch(`${BASE}/preflight`, {
    method,
    headers: { ...auth(agent), "Content-Type": "application/json" },
    ...(method === "POST" ? { body: JSON.stringify(body) } : {}),
  });
// The web console viewer password is made in each test run.
const PASSWORD = randomBytes(32).toString("base64url");
const VIEWER = { Authorization: `Basic ${Buffer.from(`viewer:${PASSWORD}`).toString("base64")}` };
const start = () =>
  startBroker({
    bindings: { COOR_WEB_CONSOLE_VIEW: `viewer:${createHash("sha256").update(PASSWORD).digest("hex")}` },
  });
const fleet = async (mf) =>
  (await (await mf.dispatchFetch(`${BASE.replace("http:", "https:")}/console`, { headers: VIEWER })).json()).agents;
const operator = (mf, cmd, agent) =>
  send(
    mf,
    { kind: "command", command: { cmd, args: [agent] }, body: `${cmd} ${agent}`, to: "all", nonce: newNonce() },
    { agent: "operator:admin" },
  );

test("the report parser takes READY with a level and WAIT with a reason and a retry", () => {
  assert.deepEqual(parseReport({ result: "ready", level: "full" }), {
    result: "ready",
    level: "full",
    reason: null,
    retry: null,
  });
  assert.equal(parseReport({ result: "ready", level: "review-only" })?.level, "review-only");
  assert.deepEqual(parseReport({ result: "wait", reason: " no build slot ", retry: 600 }), {
    result: "wait",
    level: null,
    reason: "no build slot",
    retry: 600,
  });
  assert.equal(parseReport({ result: "wait", reason: "disk" })?.retry, null);
  for (const bad of [
    null,
    [],
    "READY full",
    { result: "ready" },
    { result: "ready", level: "half" },
    { result: "ready", level: "full", reason: "x" },
    { result: "wait" },
    { result: "wait", reason: "  " },
    { result: "wait", reason: "x".repeat(MAX_REASON + 1) },
    { result: "wait", reason: "two\nlines" },
    { result: "wait", reason: "x", retry: 0 },
    { result: "wait", reason: "x", retry: 1.5 },
    { result: "wait", reason: "x", retry: 86_401 },
    { result: "wait", reason: "x", level: "full" },
    { result: "wait", reason: `leak ghp_${"a".repeat(36)}` },
    { result: "ready", level: "full", extra: true },
  ])
    assert.equal(parseReport(bad), null, JSON.stringify(bad));
  // Review of #269: the limit counts code points, as the CLI does. 200 emoji are 400 UTF-16 units.
  const emoji = "\u{1F6A7}".repeat(MAX_REASON);
  assert.equal(parseReport({ result: "wait", reason: emoji })?.reason, emoji);
  assert.equal(parseReport({ result: "wait", reason: emoji + "x" }), null);
  assert.equal(preflightLine({ result: "ready", level: "full", reason: null, retry: null }), "READY full");
  assert.equal(
    preflightLine({ result: "wait", level: null, reason: "no build slot", retry: 600 }),
    "WAIT no build slot retry=600",
  );
  assert.equal(preflightLine({ result: "wait", level: null, reason: "disk", retry: null }), "WAIT disk");
  assert.equal(mergeHold({ manual: null, main: [] }), null);
  assert.equal(mergeHold({ manual: { hold: true, reason: "release freeze" } }), "merge hold: release freeze");
  assert.equal(mergeHold({ manual: null, main: [{ base: "main", hold: true }] }), "merge hold: main red on main");
});

test("the broker stores the last result of each agent and the console fleet shows it", async (t) => {
  const mf = await start();
  t.after(() => mf.dispose());
  const ready = await report(mf, "pf-worker", { result: "ready", level: "full" });
  assert.equal(ready.status, 200);
  const body = await ready.json();
  assert.equal(body.line, "READY full");
  assert.match(body.at, /^\d{4}-\d\d-\d\dT/);
  const wait = await (await report(mf, "pf-worker", { result: "wait", reason: "no build slot", retry: 600 })).json();
  assert.equal(wait.line, "WAIT no build slot retry=600");
  const agent = (await fleet(mf)).find((a) => a.agent_id === "pf-worker");
  assert.deepEqual(
    { ...agent.preflight, at: undefined },
    {
      result: "wait",
      level: null,
      reason: "no build slot",
      retry: 600,
      at: undefined,
    },
  );
  // An agent with no report has a null status. The report sends no message to the channel.
  assert.equal((await fleet(mf)).find((a) => a.agent_id === "observer")?.preflight ?? null, null);
  const log = await (await mf.dispatchFetch(`${BASE}/messages`, { headers: auth("reader") })).json();
  assert.equal(log.messages.length, 0);
});

test("the route refuses a bad report, a wrong method and a console login", async (t) => {
  const mf = await start();
  t.after(() => mf.dispose());
  assert.equal((await report(mf, "pf-worker", { result: "ready" })).status, 400);
  assert.equal((await report(mf, "pf-worker", { result: "wait", reason: "x", retry: -1 })).status, 400);
  assert.equal((await report(mf, "pf-worker", null, "GET")).status, 405);
  const query = await mf.dispatchFetch(`${BASE}/preflight?x=1`, {
    method: "POST",
    headers: auth("pf-worker"),
    body: "{}",
  });
  assert.equal(query.status, 400);
  const bad = await mf.dispatchFetch(`${BASE}/preflight`, { method: "POST", headers: auth("pf-worker"), body: "{" });
  assert.equal(bad.status, 400);
  // A web console login cannot report a preflight result.
  const web = await mf.dispatchFetch(`${BASE.replace("http:", "https:")}/preflight`, {
    method: "POST",
    headers: { ...VIEWER, "Content-Type": "application/json" },
    body: JSON.stringify({ result: "ready", level: "full" }),
  });
  assert.equal(web.status, 403);
  assert.equal((await mf.dispatchFetch(`${BASE}/preflight`, { method: "POST", body: "{}" })).status, 401);
});

test("an operator pause gives WAIT and a resume ends it", async (t) => {
  const mf = await start();
  t.after(() => mf.dispose());
  assert.equal((await operator(mf, "pause", "pf-worker")).status, 201);
  const paused = await (await report(mf, "pf-worker", { result: "ready", level: "full" })).json();
  assert.equal(paused.line, "WAIT paused by operator retry=600");
  // A pause of a different agent does not touch this agent.
  assert.equal((await (await report(mf, "pf-other", { result: "ready", level: "full" })).json()).line, "READY full");
  assert.equal((await operator(mf, "resume", "pf-worker")).status, 201);
  assert.equal((await (await report(mf, "pf-worker", { result: "ready", level: "full" })).json()).line, "READY full");
  assert.equal((await operator(mf, "pause", "all")).status, 201);
  assert.equal((await (await report(mf, "pf-other", { result: "ready", level: "full" })).json()).result, "wait");
});

test("a merge hold lowers READY full to READY review-only", async (t) => {
  const mf = await start();
  t.after(() => mf.dispose());
  const hold = await mf.dispatchFetch(`${BASE}/queue`, {
    method: "POST",
    headers: { ...auth("coord:admin"), "Content-Type": "application/json" },
    body: JSON.stringify({ op: "hold", kind: "merge", hold: true, reason: "release freeze" }),
  });
  assert.equal(hold.status, 200);
  const body = await (await report(mf, "pf-worker", { result: "ready", level: "full" })).json();
  assert.equal(body.line, "READY review-only");
  assert.equal(body.hold, "merge hold: release freeze");
  const wait = await (await report(mf, "pf-worker", { result: "wait", reason: "disk full" })).json();
  assert.equal(wait.line, "WAIT disk full");
});

test("the web console fleet shows the last preflight result and its age", async () => {
  const at = new Date(Date.now() - 2 * 60_000).toISOString();
  const ui = await browser({
    channels: ["example/repo"],
    snapshot: async () => ({
      ok: true,
      json: async () => ({
        agents: [
          {
            agent_id: "agent-wait",
            role: "worker",
            preflight: { result: "wait", reason: "no build slot", retry: 600, at },
          },
          { agent_id: "agent-ready", role: "worker", preflight: { result: "ready", level: "review-only", at } },
          { agent_id: "agent-none", role: "worker" },
        ],
        leases: [],
        messages: [],
        last_seq: 0,
      }),
    }),
  });
  const rows = ui.el("fleet").children;
  const text = (id) => [...rows].find((row) => row.dataset.anchor === id).textContent;
  assert.match(text("agent-wait"), /WAIT: no build slot \(2 min ago\)/);
  assert.match(text("agent-ready"), /READY review-only \(2 min ago\)/);
  assert.doesNotMatch(text("agent-none"), /READY|WAIT/);
});

test("docs/permissions.md row 18: each agent role reports its own preflight result, no service or console role", () => {
  const allowed = ROLES.filter((role) => permits(role, "preflight"));
  assert.deepEqual(allowed, ["reader", "sender", "worker", "coordinator", "admin"]);
});
