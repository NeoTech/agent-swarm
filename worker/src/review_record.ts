// The result of a review slot on the merge entry of the same head (NeoTech/agent-swarm#185): broker state only, no GitHub read; docs/decisions/185-merge-entry-clean-review.md.

/** The verdict that the holder of a review lease gives on `release`. */
export type Verdict = "clean" | "changes";
export const VERDICTS: readonly Verdict[] = ["clean", "changes"];
/** The most review results that one channel keeps. The oldest result goes first. */
export const MAX_REVIEWS = 32;

/** One recorded review result: the exact PR, head and base, the verdict, the reviewer and the broker time. */
export interface ReviewRecord {
  pr: number;
  head: string;
  base: string;
  verdict: Verdict;
  agent: string;
  at: number;
}

/**
 * Why a merge entry has no clean review of its head:
 * `no_review` (no result for this PR), `stale_review` (a result for a different head or base only),
 * `changes_requested` (the last result of this head is `changes`).
 */
export type ReviewWarning = "no_review" | "stale_review" | "changes_requested";

interface Identity {
  kind: "review" | "merge";
  pr: number;
  head: string;
  base: string;
}

/**
 * The records with `record` added. A new result of the same PR, head and base replaces the old one. Above
 * MAX_REVIEWS, the oldest result that no queued merge entry of `entries` needs goes first; only if each one is
 * needed does the oldest go. The queue holds at most 10 entries, so that last case cannot happen today.
 */
export function recordReview(
  records: readonly ReviewRecord[],
  record: ReviewRecord,
  entries: readonly Identity[],
): ReviewRecord[] {
  const same = (a: Identity | ReviewRecord, b: ReviewRecord) => a.pr === b.pr && a.head === b.head && a.base === b.base;
  const list = [...records.filter((r) => !same(record, r)), record];
  while (list.length > MAX_REVIEWS) {
    const spare = list.findIndex((r) => !entries.some((e) => e.kind === "merge" && same(e, r)));
    list.splice(spare === -1 ? 0 : spare, 1);
  }
  return list;
}

/** The recorded result of the exact PR, head and base, if any. */
export function reviewOf(records: readonly ReviewRecord[], e: Identity): ReviewRecord | undefined {
  return records.find((r) => r.pr === e.pr && r.head === e.head && r.base === e.base);
}

/** The warning of a merge entry, or null when the exact head has a clean review. A review entry has no warning. */
export function reviewWarning(records: readonly ReviewRecord[], e: Identity): ReviewWarning | null {
  if (e.kind !== "merge") return null;
  const record = reviewOf(records, e);
  if (record !== undefined) return record.verdict === "clean" ? null : "changes_requested";
  return records.some((r) => r.pr === e.pr) ? "stale_review" : "no_review";
}

/**
 * The review fields of a merge entry for an answer, `list` and the console data: `review` and `review_warning`.
 * Computed on each read. A queue event body takes only `review_warning` from it (#242): the event stays small.
 */
export function reviewFields(
  records: readonly ReviewRecord[],
  e: Identity,
): { review?: { verdict: Verdict; agent: string; at: number }; review_warning?: ReviewWarning } {
  if (e.kind !== "merge") return {};
  const record = reviewOf(records, e);
  const warning = reviewWarning(records, e);
  return {
    ...(record === undefined ? {} : { review: { verdict: record.verdict, agent: record.agent, at: record.at } }),
    ...(warning === null ? {} : { review_warning: warning }),
  };
}

/** The entries with the review fields added to each merge entry. A review entry is unchanged. */
export function withReviews<T extends Identity>(records: readonly ReviewRecord[], entries: readonly T[]): T[] {
  return entries.map((e) => (e.kind === "merge" ? { ...e, ...reviewFields(records, e) } : e));
}

/** The refusal text when the channel rule `require_clean_review` is on and the entry has no clean review, or null. */
export function reviewRefusal(required: boolean, records: readonly ReviewRecord[], e: Identity): string | null {
  if (!required) return null;
  const warning = reviewWarning(records, e);
  return warning === null
    ? null
    : `the channel needs a clean review of PR ${e.pr} at this head before a merge (${warning})`;
}
