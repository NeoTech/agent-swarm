// The link chain lease -> branch -> PR -> review slot -> merge entry of NeoTech/agent-swarm#188: a read-only join of the lease list and the queue snapshot (docs/protocol.md, sections 7 and 15).

/** The part of a queue entry that the chain shows. */
export interface QueueLink {
  key: string;
  state: string;
  agent: string;
  pr: number;
  head: string;
  base: string;
  branch?: string;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** The queue entries of a snapshot, with only the fields of the chain. A bad entry is skipped: the chain is a view. */
function queueEntries(queue: unknown): { kind: string; link: QueueLink }[] {
  if (!isRecord(queue) || !Array.isArray(queue["entries"])) return [];
  const result: { kind: string; link: QueueLink }[] = [];
  for (const entry of queue["entries"] as unknown[]) {
    if (!isRecord(entry)) continue;
    const { kind, key, state, agent, pr, head, base, branch } = entry;
    if (
      typeof kind !== "string" ||
      typeof key !== "string" ||
      typeof state !== "string" ||
      typeof agent !== "string" ||
      typeof pr !== "number" ||
      typeof head !== "string" ||
      typeof base !== "string"
    )
      continue;
    const link: QueueLink = { key, state, agent, pr, head, base };
    if (typeof branch === "string") link.branch = branch;
    result.push({ kind, link });
  }
  return result;
}

/**
 * Add the chain to each lease of a list answer that has a link. A lease with a
 * pull request matches the queue entries of that pull request. A lease with a
 * branch and no pull request matches the entries that name that branch. The
 * lease gets `review_slot` and `merge_entry`: the entry, or null if none
 * exists. A lease with no link gets no new field, so an old client sees the
 * answer as before.
 */
export function withLinks(leases: unknown, queue: unknown): unknown {
  if (!Array.isArray(leases)) return leases;
  const entries = queueEntries(queue);
  return leases.map((lease: unknown) => {
    if (!isRecord(lease)) return lease;
    const pr = typeof lease["pr"] === "number" ? lease["pr"] : null;
    const branch = typeof lease["branch"] === "string" ? lease["branch"] : null;
    if (pr === null && branch === null) return lease;
    const find = (kind: string): QueueLink | null =>
      entries.find(
        (entry) => entry.kind === kind && (pr !== null ? entry.link.pr === pr : entry.link.branch === branch),
      )?.link ?? null;
    return { ...lease, review_slot: find("review"), merge_entry: find("merge") };
  });
}
