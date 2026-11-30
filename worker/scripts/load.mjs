// Runs the full local benchmark and checks the time targets from issue #27.

import { runLocalLoad } from "./load_local.mjs";
import { fullLoad, targets } from "./load_scenario.mjs";
import { BIN, skip } from "../test/support/cli_bin.mjs";

try {
  if (skip) throw new Error("build the coor binary before running the load test");
  const measurements = await runLocalLoad(BIN);
  console.log(JSON.stringify({ workload: fullLoad, measurements, targets }, null, 2));
  if (
    measurements.deliveryP95Ms >= targets.deliveryP95Ms ||
    measurements.worstMonitorP95Ms >= targets.deliveryP95Ms ||
    measurements.leaseRaceMs >= targets.leaseRaceMs ||
    measurements.replayMs >= targets.replayMs
  ) {
    console.error("The workload exceeded a local time target.");
    process.exitCode = 1;
  }
} catch (error) {
  console.error(`Load test failed: ${error.message}`);
  process.exitCode = 1;
}
