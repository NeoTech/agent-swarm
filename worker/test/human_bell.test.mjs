// The console bell ignores a client human flag (NeoTech/agent-swarm#232, docs/protocol.md section 23): local Miniflare broker and an isolated browser model only.
import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { test } from "node:test";
import { Response } from "miniflare";
import { BASE, replay, send, startBroker } from "./support/broker.mjs";
import { issueToken, newAdminSecret } from "./support/tokens.mjs";
import { browser } from "./helpers/web_console_browser.mjs";

const channel = BASE.replace("http:", "https:");
const random = () => randomBytes(32).toString("hex");

/** A broker with GitHub console login on (a mock GitHub API) and agent tokens of each sending role. */
async function setup(t) {
  const secret = newAdminSecret();
  const githubToken = `gho_${random()}`;
  const mf = await startBroker({
    devAuth: false,
    bindings: { COOR_ADMIN_SECRET: secret, COOR_GITHUB_CLIENT_ID: "testclient", COOR_GITHUB_CLIENT_SECRET: random() },
    outboundService: async (req) => {
      const url = new URL(req.url);
      if (url.pathname === "/applications/testclient/token")
        return Response.json({ user: { login: "ExampleUser", id: 123 } });
      return Response.json({
        full_name: "NeoTech/Camcraft",
        private: false,
        permissions: { pull: true, push: true, admin: true, maintain: true },
      });
    },
  });
  t.after(() => mf.dispose());
  const enabled = await mf.dispatchFetch(`${channel}/login/config`, {
    method: "PUT",
    headers: { Authorization: `Bearer ${secret}`, "Content-Type": "application/json" },
    body: '{"login":"on"}',
  });
  assert.equal(enabled.status, 200);
  const login = await mf.dispatchFetch(`${channel}/login`, {
    method: "POST",
    headers: { Authorization: `Bearer ${githubToken}`, "Content-Type": "application/json" },
    body: '{"role":"console"}',
  });
  assert.equal(login.status, 201);
  const tokens = { console: (await login.json()).token };
  for (const role of ["sender", "worker", "coordinator", "reader"])
    tokens[role] = (await issueToken(mf, secret, `agent-${role}`, role)).token;
  return { mf, tokens };
}

/** The bell count of the viewer web-console-operator for these stored messages. */
async function bell(messages) {
  const b = await browser({
    channels: ["example/repo"],
    writable: true,
    snapshot: async () => ({
      ok: true,
      json: async () => ({
        viewer: "web-console-operator",
        agents: [],
        leases: [],
        messages,
        last_seq: messages.at(-1)?.seq || 0,
      }),
    }),
  });
  return b.el("bell").textContent;
}

test("human: true from an agent role is stored with 201 but does not ring the bell", async (t) => {
  const { mf, tokens } = await setup(t);
  for (const role of ["sender", "worker", "coordinator"]) {
    const sent = await send(
      mf,
      { to: "all", kind: "msg", body: `marked by ${role}`, human: true, nonce: `human-${role}-232` },
      { token: tokens[role] },
    );
    assert.equal(sent.status, 201, `${role} keeps working with human: true`);
    const stored = await sent.json();
    assert.equal(stored.human, true, "the broker still stores the flag");
    assert.equal(stored.from, `agent-${role}`);
  }
  const history = await replay(mf, "?after=0", { token: tokens.reader });
  assert.equal(history.status, 200);
  assert.equal(history.body.messages.length, 3);
  assert.equal(await bell(history.body.messages), "🔔 0");
});

test("a console session message and a notify message still ring the bell", async (t) => {
  const { mf, tokens } = await setup(t);
  const person = await send(mf, { to: "all", kind: "msg", body: "From a person" }, { token: tokens.console });
  assert.equal(person.status, 201);
  const personMessage = await person.json();
  assert.equal(personMessage.human, true);
  assert.deepEqual(personMessage.operator, { github_id: 123, login: "ExampleUser" });
  const notice = await send(
    mf,
    { to: "all", kind: "msg", body: "Release v0.1.3 is out", notify: true, nonce: "notify-232" },
    { token: tokens.worker },
  );
  assert.equal(notice.status, 201);
  const spoof = await send(
    mf,
    { to: "all", kind: "msg", body: "Not a person", human: true, nonce: "spoof-232" },
    { token: tokens.sender },
  );
  assert.equal(spoof.status, 201);
  const history = await replay(mf, "?after=0", { token: tokens.reader });
  assert.equal(history.body.messages.length, 3);
  assert.equal(await bell(history.body.messages), "🔔 2");
});
