// Profile migration, bounds and transaction checks on local SQLite; Cloudflare storage docs and issue #119.
import assert from "node:assert/strict";
import { test } from "node:test";
import { Profiles } from "../dist/profiles.js";
import { ConsoleDesk } from "../dist/console_desk.js";
import { MessageLog } from "../dist/log.js";
import { LeaseTable } from "../dist/lease_table.js";
import { TokenTable } from "../dist/token_table.js";
import { AuditLog } from "../dist/audit.js";
import { storage } from "./support/sqlite.mjs";
import { defaultLimits } from "../dist/token_rules.js";
import { mintToken } from "../dist/auth.js";
import { ChannelAdmin } from "../dist/channel_admin.js";
import { Gate } from "../dist/gate.js";
import { LoginDesk } from "../dist/login_desk.js";

function fixture() {
  const store = storage(),
    log = new MessageLog(store),
    tokens = new TokenTable(store),
    desk = new ConsoleDesk(store, log);
  new LeaseTable(store);
  const audit = new AuditLog(store),
    gate = new Gate(tokens, audit);
  return { store, log, tokens, desk, audit, gate };
}
const caller = { agent: "operator", actor: "test", role: "admin", token: null, expires: null, limits: null };

test("upgrade seeds current agents once and preserves later owner changes", () => {
  const { store, desk, audit } = fixture();
  desk.seen("legacy", "worker", Date.now(), "connect");
  const profiles = new Profiles(store);
  assert.equal(profiles.metadata("legacy").owner, "mkinney");
  assert.equal(
    profiles.serve("POST", { agent_id: "legacy", owner: "Other" }, null, caller, false, Date.now(), audit).status,
    200,
  );
  desk.seen("new-agent", "worker", Date.now());
  const restarted = new Profiles(store);
  assert.equal(restarted.metadata("legacy").owner, "other");
  assert.equal(restarted.metadata("new-agent").owner, null);
  assert.equal(new Profiles(fixture().store).metadata("legacy").owner, null);
});

test("profile changes and token owner assignment roll back together on storage failure", async () => {
  const { store, tokens, gate, audit } = fixture();
  const admin = new ChannelAdmin(store, gate, audit, {
    serve() {
      throw new Error("not used");
    },
  });
  const minted = await mintToken();
  const command = {
    channel: "example/repo",
    id: minted.id,
    hash: minted.hash,
    input: { agent: "worker", owner: "ExampleUser", role: "worker", ttl_days: 30, limits: defaultLimits("worker") },
  };
  store.failOn = "INSERT INTO agent_profiles";
  assert.throws(() =>
    admin.serve(new Request("https://channel/tokens/issue", { method: "POST" }), command, caller, Date.now()),
  );
  assert.equal(tokens.list(Date.now()).length, 0);
  assert.equal((await audit.read().json()).entries.length, 0);
  store.failOn = "INSERT INTO audit_entries";
  assert.throws(() =>
    admin.profiles.serve(
      "POST",
      { agent_id: "worker", contact: "private@example.invalid" },
      null,
      caller,
      false,
      Date.now(),
      audit,
    ),
  );
  assert.equal(admin.profiles.metadata("worker").contact, "");
});

test("profile bounds cover admin edits, token issue and GitHub login before a token is created", async () => {
  const { store, tokens, gate, audit } = fixture();
  const admin = new ChannelAdmin(store, gate, audit, {});
  for (let i = 0; i < 512; i++) admin.profiles.assign(`worker-${i}`, "ExampleUser");
  assert.equal(
    admin.profiles.serve("POST", { agent_id: "extra", purpose: "Build" }, null, caller, false, Date.now(), audit)
      .status,
    409,
  );
  const minted = await mintToken();
  const request = new Request("https://channel/tokens/issue", { method: "POST" });
  const input = { agent: "extra", owner: "ExampleUser", role: "worker", ttl_days: 30, limits: defaultLimits("worker") };
  assert.equal(
    admin.serve(request, { channel: "example/repo", id: minted.id, hash: minted.hash, input }, caller, Date.now())
      .response.status,
    409,
  );
  const login = new LoginDesk(store.sql, tokens, audit, admin.profiles);
  login.configure({ login: "on" });
  const response = login.handle(
    "/login/issue",
    {
      channel: "example/repo",
      account: 123,
      login: "ExampleUser",
      permission: "push",
      id: minted.id,
      hash: minted.hash,
    },
    Date.now(),
  ).response;
  assert.equal(response.status, 409);
  assert.equal(tokens.list(Date.now()).length, 0);
  assert.equal(
    admin.profiles.serve("POST", { agent_id: "worker-0", purpose: "Build" }, null, caller, false, Date.now(), audit)
      .status,
    200,
  );
});

test("a profile name refused by a full alias table is a clean 409 and changes nothing", () => {
  const { store, audit } = fixture();
  const profiles = new Profiles(store),
    now = Date.now();
  for (let i = 0; i < 512; i++) store.sql.exec("INSERT INTO agent_aliases VALUES (?, ?)", `named-${i}`, `Name ${i}`);
  const response = profiles.serve(
    "POST",
    { agent_id: "worker", name: "Pilot", purpose: "Build" },
    null,
    caller,
    false,
    now,
    audit,
  );
  assert.equal(response.status, 409);
  assert.equal(profiles.metadata("worker").purpose, "");
  assert.equal(store.sql.exec("SELECT agent FROM agent_profiles WHERE agent = 'worker'").toArray().length, 0);
});

test("admin owner changes survive login and new owners can edit GitHub-named profiles", async () => {
  const { store, tokens, audit } = fixture();
  const profiles = new Profiles(store),
    now = Date.now();
  profiles.assign("gh-123.worker", "NewOwner");
  profiles.login("first-id", "gh-123.worker", 123, "OldOwner");
  assert.equal(profiles.metadata("gh-123.worker").owner, "newowner");
  profiles.login("second-id", "gh-456.worker", 456, "NewOwner");
  const owner = { ...caller, agent: "gh-456.worker", role: "worker", token: "second-id" };
  assert.equal(
    profiles.serve("POST", { agent_id: "gh-123.worker", purpose: "Transferred agent" }, null, owner, true, now, audit)
      .status,
    200,
  );
  // Public profile text cannot fake an authenticated token identity.
  assert.equal(
    profiles.serve(
      "POST",
      { agent_id: "gh-123.worker", purpose: "Spoof" },
      null,
      { ...owner, token: "not-a-login-token" },
      true,
      now,
      audit,
    ).status,
    403,
  );
  assert.equal(tokens.list(now).length, 0);
});
