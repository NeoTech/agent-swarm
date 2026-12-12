// The parts that each runner desk of NeoTech/agent-swarm#304 shares: the caller, the settings, the audit lines and the events of one request; docs/decisions/304-runner-enrolment.md, sections 9 and 13.2.
import type { AuditLog, AuditWhat } from "./audit.js";
import type { MessageLog } from "./log.js";
import { BROKER_AGENT, type Envelope } from "./protocol.js";
import { type RunnerSettings, type Sql, readSettings } from "./runner_settings.js";
import type { Caller } from "./token_rules.js";

/** One request in one storage transaction. The caller logs `lines` and sends `messages` after the commit. */
export class RunnerContext {
  readonly lines: string[] = [];
  readonly messages: Envelope[] = [];
  constructor(
    readonly sql: Sql,
    private readonly audit: AuditLog,
    private readonly log: MessageLog,
    readonly channel: string,
    /** Null for the work of the alarm. */
    readonly caller: Caller | null,
    readonly now: number,
  ) {}

  get settings(): RunnerSettings {
    return readSettings(this.sql);
  }

  /** The name in an audit line. */
  get who(): string {
    return this.caller?.actor ?? BROKER_AGENT;
  }

  /** True for an `admin` token and the admin secret. A protected label needs it (D3). */
  get isAdmin(): boolean {
    return this.caller?.role === "admin";
  }

  record(what: AuditWhat, target: string, why = "", who = this.who): void {
    this.lines.push(this.audit.record(who, what, target, why, this.now));
  }

  /** Put one event in the channel log. The broker makes each body, so no body holds a client text or a secret. */
  post(from: string, to: string, event: string, body: string): void {
    const input = { channel: this.channel, from, to, kind: "event" as const, event, body, nonce: null };
    this.messages.push(this.log.append(input, this.now).message);
  }
}

export const answer = (body: unknown, status = 200): Response =>
  Response.json(body, { status, headers: { "Cache-Control": "no-store" } });

/** The labels as one audit text. */
export const labelText = (labels: readonly string[]): string => labels.join(",") || "none";

export function textOf(row: Record<string, unknown>, key: string): string {
  const value = row[key];
  if (typeof value !== "string") throw new Error(`runner storage: column ${key} is not text`);
  return value;
}

export function numberOf(row: Record<string, unknown>, key: string): number {
  const value = row[key];
  if (typeof value !== "number") throw new Error(`runner storage: column ${key} is not a number`);
  return value;
}
