// The client kind of a stream (NeoTech/agent-swarm#463): `monitor`, `wrap` or `agent-run`, from the X-Coor-Client-Kind header of docs/protocol.md (section 16). Display only: it grants no authority.
import { holdsToken } from "./token_rules.js";

/** The request header that names the kind of client that opens a stream. */
export const CLIENT_KIND_HEADER = "X-Coor-Client-Kind";

export type ClientKind = "monitor" | "wrap" | "agent-run";

/** What a stream said of its client. `tool` and `nudges` are set only for `wrap`. */
export interface ClientMark {
  kind: ClientKind;
  /** The tool profile of `coor wrap`, or null when the wrap has no profile. */
  tool: string | null;
  /** True when `coor wrap` types nudge lines. */
  nudges: boolean | null;
}

/** The form of a tool profile name. `none` is not a name: it means no profile. */
const TOOL_NAME = /^[a-z0-9][a-z0-9._-]{0,31}$/;
const WRAP = /^wrap; tool=([^;\s]{1,32}); nudges=(on|off)$/;

/**
 * Read the header value. A missing, long or unknown value gives null (the kind is not known):
 * the value is display only, so a bad value does not refuse the stream.
 */
export function clientKind(value: string | null | undefined): ClientMark | null {
  if (typeof value !== "string" || value.length > 64 || holdsToken(value)) return null;
  if (value === "monitor" || value === "agent-run") return { kind: value, tool: null, nudges: null };
  const wrap = WRAP.exec(value);
  if (!wrap) return null;
  const [, tool = "", nudges] = wrap;
  if (tool !== "none" && !TOOL_NAME.test(tool)) return null;
  return { kind: "wrap", tool: tool === "none" ? null : tool, nudges: nudges === "on" };
}

/** The header value of a mark: the one form that clientKind reads back. */
export function clientKindHeader(mark: ClientMark): string {
  if (mark.kind !== "wrap") return mark.kind;
  return `wrap; tool=${mark.tool ?? "none"}; nudges=${mark.nudges === true ? "on" : "off"}`;
}

/** Read a mark that the stream state kept across hibernation. */
export function storedClientKind(value: unknown): ClientMark | null {
  if (typeof value !== "object" || value === null) return null;
  const { kind, tool, nudges } = value as Record<string, unknown>;
  if (kind !== "monitor" && kind !== "wrap" && kind !== "agent-run") return null;
  return clientKind(clientKindHeader({ kind, tool: typeof tool === "string" ? tool : null, nudges: nudges === true }));
}

/** The request header of a `coor wrap` stream with the version of its deny policy (#522). */
export const DENY_POLICY_HEADER = "X-Coor-Deny-Policy";

/**
 * Read the deny policy of a stream (#522): 8 hexadecimal digits, or `none` for a tool with no
 * rules. Each other value gives null. Display only, as the client kind is.
 */
export function denyPolicy(value: unknown): string | null {
  return typeof value === "string" && /^(?:[0-9a-f]{8}|none)$/.test(value) ? value : null;
}

/** The fields of one stream in the presence answer: `client_kind`, and `wrap` for a wrap stream. */
export function presenceFields(mark: ClientMark | null): {
  client_kind: ClientKind | null;
  wrap: { tool: string | null; nudges: boolean } | null;
} {
  return {
    client_kind: mark?.kind ?? null,
    wrap: mark?.kind === "wrap" ? { tool: mark.tool, nudges: mark.nudges === true } : null,
  };
}
