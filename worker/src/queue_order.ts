// Merge order by dependency for NeoTech/agent-swarm#186; a directed graph of queued PRs with a depth-first cycle check.

/** The fields of a queue entry that the dependency order reads. */
export interface OrderEntry {
  kind: "review" | "merge";
  pr: number;
  after?: number[];
  /** The PRs of `after` that left the queue with no release: cancelled or expired, so probably not merged. */
  left_unmerged?: number[];
}

/** Which queued dependency entries block a given entry. The default: each one. */
export type Blocks = (dependency: OrderEntry) => boolean;

/**
 * The PRs of `after` that still have a merge entry in the queue (waiting or
 * active, on any base). A dependency that is not in the queue counts as
 * satisfied: it merged and released its lease, it was cancelled, or it was
 * never queued. So an entry is never blocked by a PR that the broker cannot see.
 */
export function waitsFor(entries: readonly OrderEntry[], entry: OrderEntry, blocks: Blocks = () => true): number[] {
  if (entry.kind !== "merge" || entry.after === undefined) return [];
  return entry.after.filter((pr) =>
    entries.some((other) => other !== entry && other.kind === "merge" && other.pr === pr && blocks(other)),
  );
}

/**
 * Note on each merge entry that waits for `pr` that this dependency left the
 * queue with no release (cancel or expiry). The child then reports
 * `left_unmerged`, and its agent checks GitHub before it merges.
 */
export function noteLeft(entries: readonly OrderEntry[], pr: number): void {
  for (const entry of entries)
    if (entry.kind === "merge" && entry.after?.includes(pr) === true && entry.left_unmerged?.includes(pr) !== true)
      entry.left_unmerged = [...(entry.left_unmerged ?? []), pr];
}

/**
 * Remove `pr` from `left_unmerged` on each merge entry. A dependency that was
 * queued again, merged and released is no longer a PR that left unmerged.
 */
export function clearLeft(entries: readonly OrderEntry[], pr: number): void {
  for (const entry of entries) {
    if (entry.kind !== "merge" || entry.left_unmerged?.includes(pr) !== true) continue;
    const rest = entry.left_unmerged.filter((other) => other !== pr);
    if (rest.length > 0) entry.left_unmerged = rest;
    else delete entry.left_unmerged;
  }
}

/**
 * The reason to refuse a new merge entry of `pr` that waits for `after`, or
 * null. A PR cannot wait for itself. A new entry cannot close a cycle: an
 * entry in the queue can name a PR that was not queued then, so the check
 * follows the `after` lists of the queued merge entries back to `pr`.
 */
export function dependencyRefusal(entries: readonly OrderEntry[], pr: number, after: readonly number[]): string | null {
  if (after.includes(pr)) return "a merge entry cannot wait for its own PR";
  const seen = new Set<number>();
  const stack = [...after];
  while (stack.length > 0) {
    const next = stack.pop();
    if (next === undefined || seen.has(next)) continue;
    if (next === pr) return `the dependencies close a cycle back to PR ${pr}`;
    seen.add(next);
    for (const other of entries)
      if (other.kind === "merge" && other.pr === next && other.after !== undefined) stack.push(...other.after);
  }
  return null;
}

/** The entries with `waits_for` added to each merge entry that has `after`. An entry without `after` is unchanged. */
export function withWaits<T extends OrderEntry>(
  entries: readonly T[],
  blocks: (entry: T) => Blocks = () => () => true,
): (T & { waits_for?: number[] })[] {
  return entries.map((entry) =>
    entry.after === undefined ? entry : { ...entry, waits_for: waitsFor(entries, entry, blocks(entry)) },
  );
}
