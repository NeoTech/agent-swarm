// Process routes of the channel object (NeoTech/agent-swarm#517): a new version appends one event to `all` (docs/protocol.md, section 32). The presence answer carries the same version.

import type { Aliases } from "./aliases.js";
import type { AuditLog } from "./audit.js";
import type { ConsoleDesk } from "./console_desk.js";
import type { MessageLog } from "./log.js";
import { presence } from "./presence.js";
import type { Envelope } from "./protocol.js";
import type { ProcessDesk } from "./process_version.js";
import { serveProcess } from "./process_version.js";
import type { Caller } from "./token_rules.js";

/**
 * Run one process route and publish its event. Returns the HTTP response, or
 * null when the path is not a process route. The audit line is a log line.
 */
export function postProcess(
  path: string,
  method: string,
  command: unknown,
  caller: Caller,
  now: number,
  process: ProcessDesk,
  audit: AuditLog,
  log: MessageLog,
  publish: (message: Envelope) => void,
): Response | null {
  const answer = serveProcess(path, method, command, caller, now, { process, audit, log });
  if (answer === null) return null;
  if (answer.auditLine !== undefined) console.log(answer.auditLine);
  for (const message of answer.messages) publish(message);
  return answer.response;
}

/** `GET /presence`, including the process version of each stream (#517). */
export function servePresence(sockets: WebSocket[], now: number, aliases: Aliases, desk: ConsoleDesk): Response {
  return presence(
    sockets,
    now,
    aliases,
    desk.versions,
    () => desk.activity.times(now),
    (agent) => desk.preflight.model(agent),
    () => desk.hosts.latest(now),
    () => desk.stalledAgents(now),
    desk.process,
    () => desk.jobViews(now),
  );
}
