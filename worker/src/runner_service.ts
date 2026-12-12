// The runner enrolment service of one channel (NeoTech/agent-swarm#304): who can do each operation, one storage transaction for each, the settings and the alarm; docs/protocol.md, section 31.
import type { AuditLog } from "./audit.js";
import type { LogStorage, MessageLog } from "./log.js";
import { type Envelope, errorResponse, refusalResponse } from "./protocol.js";
import { RunnerContext, answer } from "./runner_context.js";
import {
  ensureRunners,
  endAll,
  endChannel,
  finish,
  hasRunners,
  listRunners,
  nextRunnerExpiry,
  pickup,
  put,
  remove,
  request,
  runnerWork,
  settle,
  status,
  sweep,
} from "./runner_desk.js";
import {
  approve,
  enrol,
  ensureHosts,
  grant,
  hostView,
  listHosts,
  readHost,
  revokeHost,
  sweepHosts,
} from "./runner_hosts.js";
import {
  changeStatus,
  doneLabels,
  ensureLabels,
  orderLabels,
  planLabels,
  queuedChanges,
  readInventory,
  storeInventory,
  sweepChanges,
} from "./runner_labels.js";
import { ADMIN_OPS, type RunnerOp, parseRunnerOp } from "./runner_rules.js";
import {
  ADMIN_FIELDS,
  type RunnerSettings,
  type Sql,
  ensureSettings,
  keepCreator,
  previousCreator,
  readSettings,
  settingsChange,
  writeSettings,
} from "./runner_settings.js";
import { type Caller, permits } from "./token_rules.js";

/** The internal paths. The gate needs the action `admin` for the second one. */
export const RUNNERS_PATH = "/runners";
export const RUNNERS_ADMIN_PATH = "/runners/admin";

function ensureTables(sql: Sql): void {
  ensureSettings(sql);
  ensureHosts(sql);
  ensureRunners(sql);
  ensureLabels(sql);
}

/** What each reader of the channel and the console see. No field holds a secret or a full object id. */
export function runnerView(sql: Sql, now: number): object {
  ensureTables(sql);
  return {
    settings: readSettings(sql),
    hosts: listHosts(sql).map((host) => hostView(host, now)),
    runners: listRunners(sql),
    github: readInventory(sql),
  };
}

export class RunnerService {
  constructor(
    private readonly storage: LogStorage,
    private readonly audit: AuditLog,
    private readonly log: MessageLog,
  ) {
    ensureTables(storage.sql);
  }

  /** Run one operation in one transaction, then log its audit lines and send its events. */
  private run<T>(
    channel: string,
    caller: Caller | null,
    now: number,
    publish: (message: Envelope) => void,
    work: (ctx: RunnerContext) => T,
  ): T {
    const ctx = new RunnerContext(this.storage.sql, this.audit, this.log, channel, caller, now);
    const result = this.storage.transactionSync(() => {
      sweep(ctx);
      sweepHosts(ctx);
      sweepChanges(ctx);
      return work(ctx);
    });
    for (const line of ctx.lines) console.log(line);
    for (const message of ctx.messages) publish(message);
    return result;
  }

  serve(path: string, command: unknown, caller: Caller, now: number, publish: (message: Envelope) => void): Response {
    const { channel, value } = command as { channel: string; value: unknown };
    const op = parseRunnerOp(value);
    if (!op.ok) return refusalResponse(op.refusal);
    // The gate admitted the caller for the action of the path, so the path must be the one of the operation.
    if (ADMIN_OPS.has(op.value.op) && path !== RUNNERS_ADMIN_PATH)
      return errorResponse(403, "forbidden", "this operation needs the role admin or channel-admin");
    return this.run(channel, caller, now, publish, (ctx) => this.dispatch(ctx, caller, op.value));
  }

  private dispatch(ctx: RunnerContext, caller: Caller, op: RunnerOp): Response {
    const admin = permits(caller.role, "admin");
    switch (op.op) {
      case "list":
        return answer(runnerView(ctx.sql, ctx.now));
      case "config":
        return configure(ctx, op.set);
      case "approve":
        return approve(ctx, op);
      case "grant":
        return grant(ctx, op);
      case "revoke": {
        const host = revokeHost(ctx, op.host, op.reason, endAll(ctx, op.host));
        return host === null
          ? errorResponse(404, "not_found", "the channel has no such runner host")
          : answer(hostView(host, ctx.now));
      }
      case "labels":
        return orderLabels(ctx, op);
      case "label_status":
        return changeStatus(ctx, op);
      case "remove":
        if (!admin && !permits(caller.role, "lease")) break;
        return remove(ctx, caller.agent, admin, op);
      case "enrol":
      case "unenrol":
      case "request":
      case "pickup":
      case "finish":
        // A host starts code for the channel, so it has the role of an agent that does work.
        if (caller.agent === "" || !permits(caller.role, "lease")) break;
        return this.host(ctx, caller.agent, op);
      case "status":
        return caller.agent === "" ? errorResponse(404, "not_found", "no such runner") : status(ctx, caller.agent, op);
      default:
        if (caller.agent === "" || !admin || !mayCreate(ctx, caller.agent, op.op)) break;
        return this.creator(ctx, caller.agent, op);
    }
    return errorResponse(403, "forbidden", "this agent cannot do this runner operation");
  }

  /** The operations of a runner host. Each one is about the host itself: the broker takes its name from the token. */
  private host(
    ctx: RunnerContext,
    agent: string,
    op: Extract<RunnerOp, { op: "enrol" | "unenrol" | "request" | "pickup" | "finish" }>,
  ): Response {
    switch (op.op) {
      case "enrol":
        return this.renewed(ctx, agent, () => enrol(ctx, agent, op));
      case "unenrol": {
        const host = revokeHost(ctx, agent, "the host ended its approval", endAll(ctx, agent));
        return host === null
          ? errorResponse(404, "not_found", "this agent is not a runner host")
          : answer(hostView(host, ctx.now));
      }
      case "request":
        return request(ctx, agent, op);
      case "pickup":
        return pickup(ctx, agent, op);
      case "finish":
        return finish(ctx, agent, op);
    }
  }

  /** The operations of the one creating agent of the channel (D6). */
  private creator(
    ctx: RunnerContext,
    agent: string,
    op: Extract<RunnerOp, { op: "work" | "put" | "settle" | "inventory" | "label_plan" | "label_done" }>,
  ): Response {
    switch (op.op) {
      case "work":
        // The creating agent compares times with the clock of the broker, not its own.
        return answer({
          now_ms: ctx.now,
          settings: ctx.settings,
          ...runnerWork(ctx),
          label_changes: ctx.settings.creator === null ? [] : queuedChanges(ctx.sql),
        });
      case "put":
        return put(ctx, agent, op);
      case "settle":
        return settle(ctx, op);
      case "inventory":
        return storeInventory(ctx, op.runners);
      case "label_plan":
        return planLabels(ctx, op);
      case "label_done":
        return doneLabels(ctx, op);
    }
  }

  /** A host with a new key keeps no runner of the old key. */
  private renewed(ctx: RunnerContext, host: string, change: () => Response): Response {
    const before = readHost(ctx.sql, host)?.public_key;
    const response = change();
    const after = readHost(ctx.sql, host)?.public_key;
    if (before !== undefined && before !== after) endAll(ctx, host);
    return response;
  }

  /**
   * The kill switch of the channel also takes the approval of each host
   * (section 7.6). Call it in the transaction of the kill switch. It returns
   * the audit lines. No reader is left, so the events go to the log only.
   */
  revokeAll(channel: string, caller: Caller, now: number): string[] {
    const ctx = new RunnerContext(this.storage.sql, this.audit, this.log, channel, caller, now);
    for (const { host } of listHosts(this.storage.sql))
      revokeHost(ctx, host, "kill switch of the channel", endAll(ctx, host));
    return ctx.lines;
  }

  nextExpiry(): number | null {
    return nextRunnerExpiry(this.storage.sql);
  }

  /** The alarm: end each secret that nobody picked up. */
  expire(now: number, publish: (message: Envelope) => void): void {
    const channel = this.log.channelName();
    const next = this.nextExpiry();
    if (channel === null || next === null || next > now) return;
    this.run(channel, null, now, publish, () => undefined);
  }
}

/** The operations that clean up GitHub after the service was turned off. */
const DRAIN_OPS: readonly RunnerOp["op"][] = ["work", "settle", "inventory"];

function mayCreate(ctx: RunnerContext, agent: string, op: RunnerOp["op"]): boolean {
  const { creator } = ctx.settings;
  return creator === null ? agent === previousCreator(ctx.sql) && DRAIN_OPS.includes(op) : agent === creator;
}

function configure(ctx: RunnerContext, set: Partial<RunnerSettings>): Response {
  const before = ctx.settings;
  const after: RunnerSettings = { ...before, ...set };
  const outside = after.protected_labels.find((label) => !after.labels.includes(label));
  if (outside !== undefined)
    return errorResponse(400, "bad_request", `the protected label ${outside} must also be in labels`);
  const changes = settingsChange(before, after);
  const guarded = ADMIN_FIELDS.find((key) => changes.some((change) => change.startsWith(`${key} `)));
  if (guarded !== undefined && !ctx.isAdmin)
    return errorResponse(403, "forbidden", `only an admin can change ${guarded}`);
  // The creating agent looks for the runners in one place: a change would hide the runners of the old one.
  const moved = after.wide_permission !== before.wide_permission || after.runner_group_id !== before.runner_group_id;
  if (moved && hasRunners(ctx.sql))
    return errorResponse(409, "runner_state", "remove the runners first: coor runner list shows them");
  if (changes.length > 0) {
    writeSettings(ctx.sql, after);
    if (after.creator === null && before.creator !== null) {
      endChannel(ctx);
      keepCreator(ctx.sql, before.creator);
    }
    ctx.record("runner_config", `runner settings: ${changes.join("; ")}`);
  }
  return answer({ settings: after });
}
