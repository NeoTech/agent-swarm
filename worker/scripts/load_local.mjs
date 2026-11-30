// Runs the coor workload from issue #27 on a fresh local broker using Miniflare and temporary files.

import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { startTokenBroker, tokenCall } from "../test/support/tokens.mjs";
import { fullLoad, measureLoad } from "./load_scenario.mjs";

export async function runLocalLoad(binary, config = fullLoad) {
  const root = await mkdtemp(join(tmpdir(), "coor-load-"));
  let mf;
  try {
    const broker = await startTokenBroker({ listen: true });
    mf = broker.mf;
    const url = new URL(await mf.ready).origin;
    async function issue(base, agent, role, limits) {
      const res = await tokenCall(mf, broker.secret, { base, body: { agent, role, limits } });
      assert.equal(res.status, 201, "local token issue status");
      return res.body.token;
    }
    async function credentials(base, count) {
      const agents = [];
      for (let index = 0; index < count; index++) {
        const agent = `agent-${index}`;
        agents.push({ agent, token: await issue(base, agent, "worker") });
      }
      const sender = await issue(base, "load-sender", "sender", { messages_per_minute: 6000 });
      return { agents, sender };
    }
    const http = {
      dispatchFetch: (target, options) => fetch(target, { ...options, signal: AbortSignal.timeout(10_000) }),
    };
    return await measureLoad(http, url, binary, root, config, credentials);
  } finally {
    try {
      await mf?.dispose();
    } finally {
      await rm(root, { recursive: true, force: true });
    }
  }
}
