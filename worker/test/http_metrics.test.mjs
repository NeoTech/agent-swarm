// HTTP metric boundary tests from docs/protocol.md and RFC 9110; no network or real credentials.
import { test } from "node:test";
import assert from "node:assert/strict";
import { httpObservation, metricsAlias, serveHttpMetrics, recordHttp } from "../dist/http_metrics.js";
import { Metrics } from "../dist/metrics.js";
import { storage } from "./support/sqlite.mjs";

test("HTTP dimensions use fixed labels and never record path or query text", () => {
  for (const path of ["/untrusted-private-text?secret=private", "/v1/channels/example/repo/untrusted-private-text"]) {
    assert.deepEqual(httpObservation(new Request(`http://localhost${path}`), 404), {
      route: "unknown",
      status: 404,
      send: false,
    });
  }
  assert.deepEqual(
    httpObservation(new Request("http://localhost/v1/channels/example/repo/messages", { method: "POST" }), 413),
    { route: "messages", status: 413, send: true },
  );
});

test("short metrics route validates exactly one channel and preserves the method", () => {
  for (const query of [
    "",
    "?channel=example",
    "?channel=example/repo/extra",
    "?channel=example/repo&extra=1",
    "?channel=example/repo&channel=other/repo",
  ])
    assert.equal(metricsAlias(new Request(`http://localhost/metrics${query}`)), null);
  const alias = metricsAlias(new Request("http://localhost/metrics?channel=Example/Repo", { method: "POST" }));
  assert.equal(alias.url, "http://localhost/v1/channels/example/repo/metrics");
  assert.equal(alias.method, "POST");
});

test("internal metric observation validates unknown input before storage", async () => {
  const metrics = new Metrics(storage());
  for (const input of [
    null,
    [],
    {},
    { route: "private", status: 200, send: false },
    { route: "health", status: 600, send: false },
    { route: "health", status: 200.5, send: false },
    { route: "health", status: 200, send: "yes" },
  ]) {
    const response = await serveHttpMetrics(
      new Request("http://internal/metrics/observe", { method: "POST", body: JSON.stringify(input) }),
      metrics,
    );
    assert.equal(response.status, 400);
  }
  assert.equal(metrics.snapshot(Date.now()).counters["http.health.2xx"], undefined);
});

test("anonymous traffic cannot create channel storage for metric counts", async () => {
  const names = [];
  const env = {
    CHANNEL: {
      idFromName: (name) => {
        names.push(name);
        return name;
      },
      get: () => ({ fetch: async () => new Response(null, { status: 204 }) }),
    },
  };
  await recordHttp(new Request("http://localhost/v1/channels/random/untrusted/messages", { method: "POST" }), 401, env);
  await recordHttp(new Request("http://localhost/v1/channels/random/other/metrics"), 400, env);
  assert.deepEqual(names, ["\u0000coor-http-metrics", "\u0000coor-http-metrics"]);
});
