// Checks the load scenario from issue #27 with the real coor binary and local Miniflare broker.

import assert from "node:assert/strict";
import { test } from "node:test";
import { runLocalLoad } from "../scripts/load_local.mjs";
import { BIN, skip } from "./support/cli_bin.mjs";

test("load scenario verifies delivery, lease contention and restart from the saved cursor", { skip }, async () => {
  const result = await runLocalLoad(BIN, {
    hotAgents: 3,
    channels: 2,
    messages: 4,
    intervalMs: 5,
    leases: 5,
    contenders: 3,
    missed: 6,
  });
  assert.equal(result.deliveries, 10);
  assert.deepEqual(Object.keys(result.p95ByChannel), ["load/channel-0", "load/channel-1"]);
  for (const elapsed of [
    result.deliveryP95Ms,
    result.worstMonitorP95Ms,
    result.sendSpanMs,
    result.leaseRaceMs,
    result.replayMs,
  ]) {
    assert.ok(Number.isFinite(elapsed) && elapsed >= 0);
  }
});
