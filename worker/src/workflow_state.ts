// The stored queue state of worker/src/workflow_desk.ts (issues #82, #186, #188, #185 and #190): one JSON row in the Durable Object SQLite table `workflow_state`.
import type { MainResult } from "./main_result.js";
import type { ReviewRecord, Verdict } from "./review_record.js";
import type { TrainRules } from "./train_rules.js";
import type { TrainBook } from "./train_state.js";

/** One review or merge entry of the queue. */
export interface Entry {
  id: number;
  kind: "review" | "merge";
  key: string;
  pr: number;
  head: string;
  base: string;
  /** The head branch of the PR, if the agent gave it on enqueue (NeoTech/agent-swarm#188). */
  branch?: string;
  /** The PRs that must leave the merge queue first (NeoTech/agent-swarm#186). Absent on an entry without a dependency. */
  after?: number[];
  /** The PRs of `after` that were cancelled or expired in the queue: probably not merged (#186). */
  left_unmerged?: number[];
  host: string;
  agent: string;
  /** `train`: a member of a live merge train (#349); the train holds the lease, the entry has none. */
  state: "waiting" | "reserved" | "active" | "train";
  priority: "normal" | "fix-hold";
  override?: "normal" | "fix-hold";
  lease_id?: string;
  reserved_until?: number;
  enqueued_at?: number;
  taken_at?: number;
  hard_limit?: number;
  expires_at?: number;
  /** The verdict of a released review: only in the `queue_released` event and answer, never stored (#185). */
  verdict?: Verdict;
  /** A merge entry that GitHub reports as conflicting, while the refresh rule is on (#352). Stored only when true. */
  conflicting?: true;
  /** The broker time of the directed refresh order of this head (#352). One order for each head. */
  refresh_ordered_at?: number;
  /** The broker time of the fallback order to `all`, when no ACK came in time (#352). */
  refresh_fallback_at?: number;
  /** True after an ACK of the order: no fallback (#352). */
  refresh_acked?: true;
  /** The id of the live train of a member (#349). Only in the state `train`. */
  train?: number;
  /** The entry forms a train of one (#349, section 10 rule 2). Stored only when true. */
  solo?: true;
}

/** The queue state of one channel. */
export interface State {
  entries: Entry[];
  serial: number;
  /** `require_clean_review` is stored only when on (#185): an absent rule is the old default. */
  rules: TrainRules & {
    review_limit: number;
    host_limit: number;
    agent_limit: number;
    require_clean_review?: true;
    /** The lease churn rules (issue #264). Absent until an admin sets them: then the defaults of lease_churn.ts apply. */
    churn_cycles?: number;
    churn_window_min?: number;
    churn_short_min?: number;
    /** The entry limits of each kind (#334). Absent until an admin sets them: then queue_invariants.ts defaults apply. */
    review_queue_max?: number;
    merge_queue_max?: number;
    /** The refresh order rule (#352). Stored only when on: an absent rule is off. */
    refresh_order?: true;
    /** The red-main bisect rule (#353). Stored only when on: an absent rule is off. */
    bisect_red_main?: true;
  };
  manual: { hold: boolean; reason: string } | null;
  /** The review results of the review slots (#185). Absent in the state of an older broker and when empty. */
  reviews?: ReviewRecord[];
  /** The last post-merge result of each base (NeoTech/agent-swarm#190). Absent in the state of an older broker. */
  main?: MainResult[];
  /** The merge trains (#349). Absent until the first train forms, so a channel in classic mode keeps its state. */
  train?: TrainBook;
}

/** The queue state of a fresh channel. */
export const emptyState = (): State => ({
  entries: [],
  serial: 0,
  rules: { review_limit: 2, host_limit: 1, agent_limit: 32 },
  manual: null,
});

/** Write one queue event to the log, in the transaction of the queue change. */
export type Event = (name: string, entry?: Entry, reason?: string, extra?: object) => void;
