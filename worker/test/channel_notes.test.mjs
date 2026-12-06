// Channel notes and the agent id pattern of NeoTech/agent-swarm#338 (docs/protocol.md, section 27); local Miniflare HTTP tests and property tests of the pattern rule.
import assert from "node:assert/strict";
import { test } from "node:test";
import { BASE, auth, startBroker } from "./support/broker.mjs";
import { fakeToken } from "./support/tokens.mjs";
import { prng } from "./support/sqlite.mjs";
import { isAgentPattern, matchesPattern, patternSubject } from "../dist/agent_pattern.js";

function notes(mf, method = "GET", body, role = "admin", base = BASE) {
  return mf.dispatchFetch(`${base}/notes`, {
    method,
    headers: { ...auth(`operator:${role}`), "Content-Type": "application/json" },
    ...(body === undefined ? {} : { body: JSON.stringify(body) }),
  });
}

const EMPTY = { text: "", agent_pattern: null, updated_at: null };

test("each token role reads the notes; only an admin or a channel-admin sets them, with an audit line", async (t) => {
  const mf = await startBroker();
  t.after(() => mf.dispose());
  // No notes: the answer is empty, so a client changes no behaviour.
  for (const role of ["reader", "sender", "worker", "coordinator", "channel-admin", "admin"]) {
    const answer = await notes(mf, "GET", undefined, role);
    assert.equal(answer.status, 200, role);
    assert.equal(answer.headers.get("Cache-Control"), "no-store");
    assert.deepEqual(await answer.json(), EMPTY);
  }
  const value = {
    text: "Name agents <login>-<host>-<tool>.\nRules: AGENTS.md",
    agent_pattern: "<login>-<host>-<tool>",
  };
  for (const role of ["reader", "sender", "worker", "coordinator"])
    assert.equal((await notes(mf, "PUT", value, role)).status, 403, role);
  assert.equal((await notes(mf, "PUT", value, "channel-admin")).status, 200);
  const shown = await (await notes(mf, "GET", undefined, "reader")).json();
  assert.equal(shown.text, value.text);
  assert.equal(shown.agent_pattern, value.agent_pattern);
  assert.ok(!Number.isNaN(Date.parse(shown.updated_at)));
  // The notes are of one channel only.
  assert.deepEqual(
    await (await notes(mf, "GET", undefined, "reader", BASE.replace("Camcraft", "Other"))).json(),
    EMPTY,
  );
  // An empty text and no pattern remove the notes.
  assert.equal((await notes(mf, "PUT", { text: "", agent_pattern: null })).status, 200);
  assert.deepEqual(await (await notes(mf, "GET")).json(), EMPTY);
  const audit = await (await mf.dispatchFetch(`${BASE}/audit`, { headers: auth("operator:admin") })).json();
  assert.deepEqual(
    audit.entries.map((e) => [e.what, e.who, e.why]),
    [
      ["notes_set", "dev:operator", "cleared"],
      ["notes_set", "dev:operator", "pattern <login>-<host>-<tool>"],
    ],
  );
  for (const method of ["POST", "DELETE"]) assert.equal((await notes(mf, method, value)).status, 405);
  assert.equal((await mf.dispatchFetch(`${BASE}/notes?x=1`, { headers: auth("operator:admin") })).status, 400);
});

test("the broker refuses bad notes and notes that hold a token, with a clean error", async (t) => {
  const mf = await startBroker();
  t.after(() => mf.dispose());
  for (const body of [
    {},
    { text: "rules" },
    { text: "rules", agent_pattern: null, extra: 1 },
    { text: 7, agent_pattern: null },
    { text: "x".repeat(4097), agent_pattern: null },
    { text: "é".repeat(2049), agent_pattern: null },
    { text: "bell \u0007", agent_pattern: null },
    { text: "escape \u001b[31m", agent_pattern: null },
    // A lone surrogate is not Unicode text; format characters turn or hide text (review of #338).
    { text: "lone \ud800 surrogate", agent_pattern: null },
    { text: "end \udc00", agent_pattern: null },
    { text: "abc‮fed", agent_pattern: null },
    { text: "zero​width", agent_pattern: null },
    { text: "﻿bom", agent_pattern: null },
    { text: "carriage\r\nreturn", agent_pattern: null },
    { text: "line separator", agent_pattern: null },
    { text: "paragraph separator", agent_pattern: null },
    { text: "next\u0085line", agent_pattern: null },
    { text: "arabic؜mark", agent_pattern: null },
    { text: "rules", agent_pattern: "" },
    { text: "rules", agent_pattern: "<login><host>" },
    { text: "rules", agent_pattern: "Upper-<x>" },
    { text: "rules", agent_pattern: "<bad name>" },
    { text: "rules", agent_pattern: "<open" },
    { text: "rules", agent_pattern: "x".repeat(65) },
    { text: `token ${fakeToken()}`, agent_pattern: null },
  ])
    assert.equal((await notes(mf, "PUT", body)).status, 400, JSON.stringify(body).slice(0, 60));
  const bad = await mf.dispatchFetch(`${BASE}/notes`, {
    method: "PUT",
    headers: { ...auth("operator:admin"), "Content-Type": "application/json" },
    body: "{not json",
  });
  assert.equal(bad.status, 400);
  // The 400 message names each refused character class, so a client can build to it (review of #342).
  const refused = await (await notes(mf, "PUT", { text: "line separator", agent_pattern: null })).json();
  for (const part of ["U+0000-U+001F", "U+007F-U+009F", "U+2028, U+2029", "U+202A-U+202E", "U+FEFF", "lone surrogate"])
    assert.ok(JSON.stringify(refused).includes(part), part);
  const tooBig = await mf.dispatchFetch(`${BASE}/notes`, {
    method: "PUT",
    headers: { ...auth("operator:admin"), "Content-Type": "application/json" },
    body: JSON.stringify({ text: "x".repeat(70_000), agent_pattern: null }),
  });
  assert.ok([400, 413].includes(tooBig.status));
  // The largest text and a pattern without a placeholder are good.
  assert.equal((await notes(mf, "PUT", { text: "é".repeat(2048), agent_pattern: "ci-bot" })).status, 200);
  assert.equal((await notes(mf, "PUT", { text: "", agent_pattern: "w-<n>" })).status, 200);
  assert.deepEqual((await (await notes(mf)).json()).agent_pattern, "w-<n>");
});

test("the pattern rule: placeholders, literals and the login alias", () => {
  assert.ok(isAgentPattern("<login>-<host>-<tool>"));
  assert.ok(isAgentPattern("ci-bot"));
  assert.ok(isAgentPattern("w.<n>_<m>"));
  for (const bad of ["", "<a><b>", "<A>", "<>", "<a", "a>", "a b", "x".repeat(65), "<a_very_long_placeholder_name>"])
    assert.ok(!isAgentPattern(bad), bad);
  const form = "<login>-<host>-<tool>";
  for (const good of ["mk-m5-claude", "mike-k-m5-codex", "a-b-c"]) assert.ok(matchesPattern(form, good), good);
  for (const bad of ["worker-one", "a--c", "-b-c", "a-b-", "a-b-c.review", "abc"])
    assert.ok(!matchesPattern(form, bad), bad);
  assert.ok(matchesPattern("ci-bot", "ci-bot"));
  assert.ok(!matchesPattern("ci-bot", "ci-bot2"));
  // A GitHub login id is checked by its alias; an id with no alias has no name to check.
  assert.equal(patternSubject("gh-123.mk-m5-claude"), "mk-m5-claude");
  assert.equal(patternSubject("gh-123"), null);
  assert.equal(patternSubject("coor338-mkinney"), "coor338-mkinney");
  // A pattern with many placeholders cannot make the check slow.
  const start = Date.now();
  assert.ok(!matchesPattern("<a>-<b>-<c>-<d>-<e>-<f>-<g>-<h>-<i>-<j>-<k>-<l>-<m>", `${"a-".repeat(31)}.`));
  assert.ok(Date.now() - start < 1000);
});

test("random patterns and ids never throw, and a literal pattern matches only itself", () => {
  const random = prng(338);
  const alphabet = "ab-_.<>xZ \u0000";
  const word = (n) =>
    Array.from({ length: Math.floor(random() * n) }, () => alphabet[Math.floor(random() * alphabet.length)]).join("");
  for (let i = 0; i < 2000; i++) {
    const pattern = word(20),
      id = word(20);
    const valid = isAgentPattern(pattern);
    const matched = matchesPattern(pattern, id);
    assert.equal(typeof matched, "boolean");
    if (!valid) assert.equal(matched, false);
    if (valid && !pattern.includes("<")) assert.equal(matched, pattern === id);
  }
});
