// The stored merge train of NeoTech/agent-swarm#349 (docs/decisions/349-merge-train.md section 6.1): the train, its candidates, the train lease and the invariants that the desk keeps and a restore checks.

/** One tested set: a prefix of the members that are left, on one train base. */
export interface Candidate {
  /** A serial in the train, from 1. */
  n: number;
  /** The candidate commit that the merger pushed. */
  commit: string;
  prs: number[];
  /** The train base that the candidate starts from. */
  base_head: string;
  /** True until the candidate gets its result, or a later candidate or a state change closes it. */
  open: boolean;
  built_at: number;
  /** `train_built` + `train_start_min`, broker clock. */
  start_deadline: number;
  /** `train_started` + `train_timeout_min`, broker clock. Absent until `train_started`. */
  deadline?: number;
  run?: number;
  result?: "green" | "red";
  /** A result that the holder read at GitHub (`train_confirm`): a removal or a split needs it (record section 16). */
  confirmed?: true;
}

/** A member of a train: a merge entry of the train base in the state `train`. */
export interface Member {
  pr: number;
  head: string;
  /** The id of the merge entry. */
  entry: number;
}

/** The live states of a train. `forming` is inside one transaction only; `landed`, `stopped` and `void` end it. */
export type LiveState = "building" | "testing" | "red" | "split" | "green" | "landing";
export type EndState = "landed" | "stopped" | "void";
export const LIVE_STATES: readonly LiveState[] = ["building", "testing", "red", "split", "green", "landing"];

export interface Train {
  id: number;
  base: string;
  state: LiveState;
  /** The members that are left (not landed, not removed), in queue order. */
  members: Member[];
  /** The PRs that this train landed, in order. */
  landed: number[];
  /** In `green` and `landing`: how many of the first members are in the landing set and not landed yet. */
  landing?: number;
  /** The train base. Set by the first `train_built`; it advances with each `train_land` without `base_moved`. */
  base_head?: string;
  candidates: Candidate[];
  /** The last candidate serial. */
  serial: number;
  lease_id: string;
  agent: string;
  expires_at: number;
  hard_limit: number;
  formed_at: number;
}

/** The train part of the queue state. Absent on a channel that never formed a train. */
export interface TrainBook {
  /** The last train id. */
  serial: number;
  /** One live train at most for each base. */
  live: Train[];
  /** The gate timeouts in a row of each base: two set the manual hold (section 9, case 2). */
  timeouts?: { base: string; count: number }[];
}

/** The most candidates that a train keeps: the oldest closed ones go first. */
export const MAX_CANDIDATES = 24;
/** The heartbeat window of the train lease (the queue lease window). */
export const TRAIN_TTL_MS = 900_000;
/** The landing time in the hard limit of the train lease. */
export const LANDING_MS = 30 * 60_000;

/** The train of `base`, if one is live. */
export function liveTrain(book: TrainBook | undefined, base: string): Train | undefined {
  return book?.live.find((t) => t.base === base);
}

/** The members of the landing set: the first `landing` members. */
export function landingSet(t: Train): Member[] {
  return t.members.slice(0, t.landing ?? 0);
}

/** The fields of a queue entry that the train invariants read. */
export interface TrainEntry {
  id: number;
  kind: "review" | "merge";
  pr: number;
  head: string;
  base: string;
  state: string;
  train?: number;
  solo?: true;
  priority?: string;
  after?: number[];
}

/**
 * The reason why the trains do not fit the entries, or null: the invariants of section 6.1 of the record. The desk
 * keeps them; the restore of a snapshot and the property test check them with this function.
 */
export function trainRefusal(entries: readonly TrainEntry[], book: TrainBook | undefined, trainMax = 8): string | null {
  const live = book?.live ?? [];
  const bases = new Set<string>();
  const ids = new Set<number>();
  for (const t of live) {
    if (bases.has(t.base)) return `the base ${t.base} has two live trains`;
    bases.add(t.base);
    if (ids.has(t.id) || t.id > (book?.serial ?? 0)) return `the train id ${t.id} is not unique`;
    ids.add(t.id);
    if (!LIVE_STATES.includes(t.state)) return `train ${t.id} has an unknown state`;
    if (entries.some((e) => e.kind === "merge" && e.base === t.base && e.state === "active"))
      return `the base ${t.base} has a train and an active merge`;
    if (t.members.length > trainMax) return `train ${t.id} has more than ${trainMax} members`;
    if (t.members.length === 0 && t.state !== "landing") return `train ${t.id} has no member`;
    if (t.members.length + t.landed.length === 0) return `train ${t.id} is empty`;
    const landing = t.landing ?? 0;
    if (landing > t.members.length) return `train ${t.id} lands more members than it has`;
    if ((t.state === "green" || t.state === "landing") === (t.landing === undefined))
      return `train ${t.id} has a landing set outside green and landing`;
    if (t.state === "green" && landing === 0) return `train ${t.id} is green with nothing to land`;
    if (t.state !== "testing" && t.candidates.some((c) => c.open)) return `train ${t.id} has an open candidate`;
    if (t.candidates.some((c) => c.n > t.serial)) return `train ${t.id} has a candidate above its serial`;
    let last = -1;
    for (const m of t.members) {
      const e = entries.find((x) => x.id === m.entry);
      if (e === undefined || e.kind !== "merge" || e.base !== t.base || e.state !== "train" || e.train !== t.id)
        return `train ${t.id} member ${m.pr} is not a train entry of its base`;
      if (e.pr !== m.pr || e.head !== m.head) return `train ${t.id} member ${m.pr} does not match its entry`;
      if (e.id <= last) return `train ${t.id} members are not in queue order`;
      last = e.id;
      if ((e.solo === true || e.priority === "fix-hold") && t.members.length + t.landed.length > 1)
        return `train ${t.id} has a solo member and other members`;
      // The `after` rule is a formation rule only: a dependency can be enqueued after formation, and a `fix-hold`
      // entry passes a dependency that the hold stops (#186). Neither makes a stored state invalid.
    }
  }
  for (const e of entries)
    if (e.state === "train" && !live.some((t) => t.id === e.train && t.members.some((m) => m.entry === e.id)))
      return `entry ${e.id} is in the state train but no live train has it`;
  return null;
}

/** The most `timeouts` rows: a new base past it drops the oldest row (the snapshot check uses the same cap). */
export const TIMEOUT_ROWS_MAX = 16;
