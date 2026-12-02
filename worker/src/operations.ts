// Admin recovery and backup routes from issue #20; HTTP and Cloudflare Durable Object APIs.

import { readJsonText } from "./body.js";
import { containsAdminSecret } from "./auth.js";
import { ChannelBackup, MAX_BACKUP_BYTES } from "./backup.js";
import { command } from "./forward.js";
import type { LogStorage, MessageLog } from "./log.js";
import { BROKER_AGENT, type Envelope, errorResponse, refusalResponse } from "./protocol.js";
import { Recovery } from "./recovery.js";
import { type Credential, holdsToken } from "./token_rules.js";

export async function operationsRoute(
  request: Request,
  url: URL,
  stub: DurableObjectStub,
  channel: string,
  credential: Credential,
  secret: string | undefined,
  resource: string[],
  checkBody: (text: string) => Promise<void> = () => Promise.resolve(),
): Promise<Response> {
  const name = resource.join("/");
  const expected = name === "backup/export" ? "GET" : "POST";
  if (!["backup/export", "backup/restore", "recovery/begin", "recovery/end"].includes(name))
    return errorResponse(404, "not_found", "unknown operation");
  if (url.search !== "" || request.method !== expected)
    return errorResponse(400, "bad_request", "invalid operation method or query");
  let value: unknown = null;
  let text = "";
  if (expected === "POST") {
    const input = await readJsonText(request, name === "backup/restore" ? MAX_BACKUP_BYTES : 1024);
    if (!input.ok) return refusalResponse(input.refusal);
    if (containsAdminSecret(secret, input.value))
      return errorResponse(400, "bad_request", "the operation contains a secret");
    text = input.value;
    try {
      value = JSON.parse(input.value) as unknown;
    } catch {
      return errorResponse(400, "bad_request", "the operation body must be JSON");
    }
  }
  const answer = await command(stub, `/${name}`, credential, { channel, value });
  // The leak check before authentication reads 16 KiB only. A longer restore body is checked
  // when the channel object admitted the caller (#154), so no other caller makes the broker scan 8 MiB.
  if (name === "backup/restore" && answer.status !== 401 && answer.status !== 403) await checkBody(text);
  return answer;
}

export class Operations {
  readonly recovery: Recovery;
  private readonly backup: ChannelBackup;
  constructor(
    private readonly storage: LogStorage,
    private readonly log: MessageLog,
  ) {
    this.recovery = new Recovery(storage);
    this.backup = new ChannelBackup(storage, log);
  }

  serve(
    path: string,
    command: unknown,
    now: number,
    publish: (message: Envelope) => void,
    admitted: () => boolean = () => true,
  ): Response {
    if (typeof command !== "object" || command === null) return errorResponse(400, "bad_request", "invalid operation");
    const input = command as Record<string, unknown>;
    if (typeof input["channel"] !== "string") return errorResponse(400, "bad_request", "missing channel");
    const channel = input["channel"];
    try {
      if (path === "/backup/export") {
        if (this.recovery.active()) return errorResponse(409, "outage_active", "end the outage marker before export");
        return Response.json(this.backup.export(channel, now), { headers: { "Cache-Control": "no-store" } });
      }
      if (path === "/backup/restore") {
        if (this.recovery.active()) return errorResponse(409, "outage_active", "end the outage marker before restore");
        this.backup.restore(input["value"], channel, now);
        return Response.json({ restored: true });
      }
      const value = input["value"];
      if (typeof value !== "object" || value === null || Array.isArray(value)) throw new Error("invalid outage marker");
      const fields = value as Record<string, unknown>;
      if (
        Object.keys(fields).length !== 1 ||
        typeof fields["id"] !== "string" ||
        !/^[A-Za-z0-9_-]{8,64}$/.test(fields["id"]) ||
        // A GitHub token can have this form: a new marker never stores it (#154). A marker from before can still end.
        (path === "/recovery/begin" && holdsToken(fields["id"]))
      )
        throw new Error("invalid outage marker");
      const id = fields["id"];
      if (path === "/recovery/begin") this.recovery.begin(id, now);
      else if (path === "/recovery/end") {
        const status = this.recovery.status(id);
        if (status === null) throw new Error("unknown outage marker");
        if (status === "ended") return Response.json({ ok: true, active: this.recovery.active() });
        if (!admitted() || this.recovery.status(id) !== "active") throw new Error("recovery caller or marker changed");
        const manual = this.storage.transactionSync(() => {
          this.recovery.end(id, Date.now());
          const message = this.log.append(
            {
              channel,
              from: BROKER_AGENT,
              to: "all",
              kind: "event",
              event: "github_recovery_unavailable",
              body: "Check the GitHub claims before work starts; reconciliation is manual",
              nonce: null,
            },
            now,
          ).message;
          console.warn("coor: check GitHub claims before work starts");
          return message;
        });
        publish(manual);
      } else return errorResponse(404, "not_found", "unknown operation");
      return Response.json({ ok: true, active: this.recovery.active() });
    } catch {
      console.error("coor: recovery or backup operation refused");
      return errorResponse(
        409,
        "operation_refused",
        "check the backup, the empty target, the outage marker and caller authorization",
      );
    }
  }
}
