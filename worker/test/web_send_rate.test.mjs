// Unit tests of the message rate of a web console login (NeoTech/agent-swarm#525) with a test clock on node:sqlite. No Cloudflare account is used.
import assert from "node:assert/strict";
import { test } from "node:test";
import { WEB_MESSAGES_PER_MINUTE, WebSendRate } from "../dist/web_send_rate.js";
import { storage } from "./support/sqlite.mjs";

const T0 = Date.parse("2026-12-19T12:00:00Z");
const login = (user) => ({ legacySender: `web-console:${user}` });
const fill = (rate, caller, now) => {
  for (let i = 0; i < WEB_MESSAGES_PER_MINUTE; i++) {
    assert.equal(rate.wait(caller, now), 0, `message ${i + 1} is in the budget`);
    rate.count(caller, now);
  }
};

test("a web login has the budget of a default token, and a new window starts after one minute", () => {
  const rate = new WebSendRate(storage());
  assert.equal(WEB_MESSAGES_PER_MINUTE, 60);
  fill(rate, login("ann"), T0);
  assert.equal(rate.wait(login("ann"), T0), 60);
  assert.equal(rate.wait(login("ann"), T0 + 59_999), 1);
  assert.equal(rate.wait(login("ann"), T0 + 60_000), 0);
  fill(rate, login("ann"), T0 + 60_000);
  assert.equal(rate.wait(login("ann"), T0 + 60_000), 60);
});

test("each web user has its own budget, and a caller with a token is not counted here", () => {
  const rate = new WebSendRate(storage());
  fill(rate, login("ann"), T0);
  assert.equal(rate.wait(login("bob"), T0), 0);
  const token = { agent: "worker-one", token: "0123456789abcdef" };
  for (let i = 0; i <= WEB_MESSAGES_PER_MINUTE; i++) rate.count(token, T0);
  assert.equal(rate.wait(token, T0), 0);
});

test("a broker clock that went back starts a new window", () => {
  const rate = new WebSendRate(storage());
  fill(rate, login("ann"), T0);
  assert.equal(rate.wait(login("ann"), T0 - 1), 0);
  rate.count(login("ann"), T0 - 1);
  assert.equal(rate.wait(login("ann"), T0 - 1), 0);
});

test("the table keeps no row of an ended window", () => {
  const store = storage();
  const rate = new WebSendRate(store);
  rate.count(login("ann"), T0);
  rate.count(login("bob"), T0 + 60_000);
  const rows = store.sql.exec("SELECT user FROM web_send_rate").toArray();
  assert.deepEqual(
    rows.map((row) => row.user),
    ["web-console:bob"],
  );
});
