// The agent id pattern of the channel notes (NeoTech/agent-swarm#338); grammar in docs/protocol.md, section 27. The CLI has the same rule in cli/src/agent_pattern.rs.

/** The longest pattern, in characters. */
export const MAX_PATTERN_LENGTH = 64;

/** One part of a pattern: literal text, or a placeholder that matches one or more name characters. */
type Part = string | null;

const PLACEHOLDER = /^<([a-z][a-z0-9_]{0,19})>/;
const LITERAL = /^[a-z0-9._-]/;

/** The parts of a pattern, or null when the text is not a pattern. Two placeholders cannot follow each other. */
function parts(pattern: string): Part[] | null {
  if (pattern.length === 0 || pattern.length > MAX_PATTERN_LENGTH) return null;
  const out: Part[] = [];
  let rest = pattern;
  while (rest.length > 0) {
    const slot = PLACEHOLDER.exec(rest);
    if (slot !== null) {
      if (out.length > 0 && out[out.length - 1] === null) return null;
      out.push(null);
      rest = rest.slice(slot[0].length);
      continue;
    }
    if (!LITERAL.test(rest)) return null;
    const last = out[out.length - 1];
    if (typeof last === "string") out[out.length - 1] = last + rest.charAt(0);
    else out.push(rest.charAt(0));
    rest = rest.slice(1);
  }
  return out;
}

export function isAgentPattern(value: unknown): value is string {
  return typeof value === "string" && parts(value) !== null;
}

/** A placeholder matches one or more of these characters. A dot is not one of them. */
function nameChar(c: string): boolean {
  return /^[a-z0-9_-]$/.test(c);
}

/**
 * True when `name` matches `pattern`. The check is a table of (part, position)
 * pairs, so its time is at most parts × length², also for a pattern with many
 * placeholders. A text that is not a pattern matches nothing.
 */
export function matchesPattern(pattern: string, name: string): boolean {
  const list = parts(pattern);
  if (list === null || name.length > 64) return false;
  // reach[i] is true when the parts so far can end at position i of the name.
  let reach = Array.from({ length: name.length + 1 }, (_, i) => i === 0);
  for (const part of list) {
    const next = new Array<boolean>(name.length + 1).fill(false);
    for (let start = 0; start <= name.length; start++) {
      if (!reach[start]) continue;
      if (typeof part === "string") {
        if (name.startsWith(part, start)) next[start + part.length] = true;
        continue;
      }
      for (let end = start; end < name.length && nameChar(name.charAt(end)); end++) next[end + 1] = true;
    }
    reach = next;
  }
  return reach[name.length] === true;
}

/**
 * The part of an agent id that the pattern checks: the alias of a GitHub
 * login id (`gh-<account>.<alias>`), else the whole id. A login id without an
 * alias gives null: it has no name to check.
 */
export function patternSubject(agent: string): string | null {
  const login = /^gh-[1-9]\d*(?:\.(.+))?$/.exec(agent);
  if (login === null) return agent;
  return login[1] ?? null;
}

/** True when the agent id passes the pattern. No pattern passes each id. */
export function agentFits(pattern: string | null, agent: string): boolean {
  if (pattern === null) return true;
  const subject = patternSubject(agent);
  return subject !== null && matchesPattern(pattern, subject);
}
