// Tests of the report split and the strict URL decode of the leak check (worker/src/token_leaks.ts, NeoTech/agent-swarm#244): each report holds at most MAX_SEEN tokens and keeps each token once, and `%+c` is no escape (WHATWG URL percent-decode), as in the CLI; pure units only, no broker.

import assert from "node:assert/strict";
import { test } from "node:test";
import { MAX_SEEN, parseSeenReport, reports, tokenTexts, urlForms } from "../dist/token_leaks.js";
import { fakeToken } from "./support/tokens.mjs";

const CHANNEL = "neotech/camcraft";
const SENDER = { id: "0123456789abcdef", hash: "a".repeat(64) };

/** `count` distinct seen tokens with a valid id and hash form. */
function seen(count, salt) {
  return Array.from({ length: count }, (_, at) => ({
    id: (salt * 1_000_000 + at).toString(16).padStart(16, "0"),
    hash: (salt * 1_000_000 + at).toString(16).padStart(64, "0"),
  }));
}

function keys(list) {
  return list.flatMap((report) =>
    report.parts.flatMap((part) => part.found.map((token) => `${part.place}|${token.id}`)),
  );
}

test("reports: a request with at most MAX_SEEN tokens is one report with each part in full", () => {
  const url = { place: "the URL of GET /messages", found: seen(12, 1) };
  const body = { place: "the body of GET /messages", found: seen(MAX_SEEN - 12, 2) };
  const out = reports(CHANNEL, SENDER, [url, body]);
  assert.equal(out.length, 1);
  assert.deepEqual(out[0], { channel: CHANNEL, sender: SENDER, parts: [url, body] });
  assert.notEqual(parseSeenReport(out[0]), null);
});

test("reports: more than MAX_SEEN tokens split into full reports, each token once, each report valid", () => {
  for (const [first, second] of [
    [MAX_SEEN + 1, 0],
    [MAX_SEEN, 1],
    [3, MAX_SEEN],
    [MAX_SEEN * 2 + 5, 7],
    [MAX_SEEN - 1, MAX_SEEN + 2],
  ]) {
    const parts = [{ place: "the URL of POST /messages", found: seen(first, 3) }];
    if (second > 0) parts.push({ place: "the body of POST /messages", found: seen(second, 4) });
    const out = reports(CHANNEL, null, parts);
    const total = first + second;
    assert.equal(out.length, Math.ceil(total / MAX_SEEN), `${first}+${second}`);
    for (const [at, report] of out.entries()) {
      const size = report.parts.reduce((sum, part) => sum + part.found.length, 0);
      // Each report but the last is full; none is over the limit or empty.
      assert.equal(size, at < out.length - 1 ? MAX_SEEN : total - MAX_SEEN * at, `${first}+${second} #${at}`);
      assert.equal(report.sender, null);
      assert.notEqual(parseSeenReport(report), null, `${first}+${second} #${at}`);
    }
    assert.deepEqual(keys(out), keys([{ parts }]), `${first}+${second}: order and count`);
  }
});

test("reports: no tokens gives no report", () => {
  assert.deepEqual(reports(CHANNEL, SENDER, []), []);
});

test("urlForms: an escape is exactly two hex digits, so %+c stays text as in the CLI check", () => {
  const token = fakeToken();
  const rest = [...token.slice(1)].map((char) => `%${char.charCodeAt(0).toString(16).padStart(2, "0")}`).join("");
  const [, decoded] = urlForms(new URL(`https://x.test/v1/channels/a/b/leases/issue%3A7?reason=%+c${rest}`));
  // `+` is a space in a query, as URLSearchParams reads it; `% c` is no escape.
  assert.ok(decoded.includes(`% ${token}`), decoded);
  assert.deepEqual(tokenTexts(decoded), [token]);
  const [, plain] = urlForms(new URL("https://x.test/a?x=%+c%-c%c%0c%7E"));
  assert.ok(plain.endsWith("x=% c%-c%c\u000c~"), plain);
});
