// Print the SQLite rows that each busy route reads and writes, on the store of NeoTech/agent-swarm#691, as a Markdown table; `rowsRead` of the Cloudflare Durable Objects SQLite storage API, local Miniflare only.
//
// Usage: node scripts/rows.mjs [--statements] [<folder of a built Worker>]

import { pathToFileURL } from "node:url";
import { resolve } from "node:path";
import { routes, startStore } from "../test/support/rows_routes.mjs";

const args = process.argv.slice(2);
const statements = args.includes("--statements");
const folder = args.find((arg) => !arg.startsWith("--"));
const cleanup = [];
try {
  const dist = folder === undefined ? undefined : pathToFileURL(`${resolve(folder)}/`);
  const broker = await startStore({ after: (work) => cleanup.push(work) }, dist);
  console.log("| Request | Rows read | Rows written |\n| --- | ---: | ---: |");
  for (const [name, work] of routes(broker)) {
    const { read, written, statements: list } = await broker.measure(work);
    console.log(`| ${name} | ${read} | ${written} |`);
    if (!statements) continue;
    for (const [query, entry] of list.sort(([, a], [, b]) => b.read - a.read).slice(0, 12))
      console.log(`    ${entry.read} read, ${entry.written} written, ${entry.calls} calls: ${query.slice(0, 160)}`);
  }
} finally {
  for (const work of cleanup) await work();
}
