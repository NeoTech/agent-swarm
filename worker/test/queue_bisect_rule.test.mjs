// The red-main bisect rule of NeoTech/agent-swarm#353: an optional channel rule that only an admin sets; the broker keeps it and the merger agent reads it. Local SQLite, broker clock, no GitHub.

import { test } from "node:test";
import assert from "node:assert/strict";
import { MessageLog } from "../dist/log.js";
import { AuditLog } from "../dist/audit.js";
import { WorkflowDesk } from "../dist/workflow_desk.js";
import { parseWorkflow } from "../dist/workflow_rules.js";
import { exportWorkflow, parseWorkflowState, workflowIsEmpty } from "../dist/backup_workflow.js";
import { storage } from "./support/sqlite.mjs";

const T0 = Date.UTC(2026, 11, 6, 12);
const caller = (agent, role = "worker") => ({ agent, role, actor: `${agent} (token 0123456789abcdef)`, limits: null });

function fixture() {
  const store = storage();
  const desk = new WorkflowDesk(store, new MessageLog(store), new AuditLog(store));
  const run = (input, agent = "agent-a", role = "worker") => desk.run("example/repo", input, caller(agent, role), T0);
  const rules = (value, agent = "admin-a", role = "admin") =>
    run({ op: "rules", kind: "merge", reason: "red main bisect", bisect_red_main: value }, agent, role);
  const list = () => run({ op: "list", kind: "merge" }).body;
  return { store, run, rules, list };
}

test("the rule is off by default: the list shows no rule and the queue state stays empty", () => {
  const f = fixture();
  assert.equal(f.list().rules.bisect_red_main, undefined);
  assert.equal(workflowIsEmpty(f.store), true);
});

test("only an admin sets the rule; the answer, the list and the audit show it", () => {
  const f = fixture();
  assert.equal(f.rules(true, "agent-a", "worker").status, 403);
  assert.equal(f.rules(true, "channel-admin-a", "channel-admin").status, 403);
  assert.equal(f.list().rules.bisect_red_main, undefined);
  const answer = f.rules(true);
  assert.equal(answer.status, 200);
  assert.equal(answer.body.bisect_red_main, true);
  assert.match(answer.auditLine, /bisect_red_main true/);
  assert.equal(f.list().rules.bisect_red_main, true);
  assert.equal(f.rules(false).status, 200);
  assert.equal(f.list().rules.bisect_red_main, undefined);
});

test("the parser takes only a boolean, and only on rules", () => {
  const parse = (v) => parseWorkflow(JSON.stringify(v)).ok;
  assert.equal(parse({ op: "rules", kind: "merge", reason: "r", bisect_red_main: true }), true);
  assert.equal(parse({ op: "rules", kind: "merge", reason: "r", bisect_red_main: "on" }), false);
  assert.equal(
    parse({
      op: "main_result",
      kind: "merge",
      base: "main",
      head: "a".repeat(40),
      run: 1,
      result: "red",
      bisect_red_main: true,
    }),
    false,
  );
});

test("a backup keeps the rule, and a channel with the rule is not empty", () => {
  const f = fixture();
  assert.equal(f.rules(true).status, 200);
  assert.equal(workflowIsEmpty(f.store), false);
  const parsed = parseWorkflowState(JSON.parse(JSON.stringify(exportWorkflow(f.store))), T0 + 1);
  assert.equal(parsed.rules.bisect_red_main, true);
  const broken = JSON.parse(JSON.stringify(exportWorkflow(f.store)));
  broken.rules.bisect_red_main = false;
  assert.throws(() => parseWorkflowState(broken, T0 + 1));
});
