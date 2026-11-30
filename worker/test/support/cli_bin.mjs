// Test support: finds the built coor binary for the end-to-end tests. A run with no binary skips those tests and says so in one warning line; with COOR_E2E=required it fails. No Cloudflare account is used.

import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";

const exe = process.platform === "win32" ? "coor.exe" : "coor";
/** The coor binary: COOR_BIN, or the debug build of this repository. */
export const BIN = process.env.COOR_BIN ?? fileURLToPath(new URL(`../../../target/debug/${exe}`, import.meta.url));

const missing = `the coor binary is not built: run "cargo build -p coor" (looked for ${BIN})`;
const found = existsSync(BIN);
if (!found && process.env.COOR_E2E === "required") {
  throw new Error(`COOR_E2E=required, but ${missing}`);
}
if (!found) {
  // A skip must not look like a pass: the line is in the output of `npm test`, on stderr.
  process.stderr.write(
    `\nWARNING: coor end-to-end tests are SKIPPED: ${missing}. "npm run test:e2e" builds it first.\n\n`,
  );
}

/** The `skip` option of each end-to-end test: false, or the reason. */
export const skip = found ? false : missing;
