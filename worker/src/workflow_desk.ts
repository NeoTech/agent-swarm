// Durable review reservations and merge leases for issue #82; Cloudflare SQLite transactions and broker lease identity.
import type { AuditLog } from "./audit.js";
import type { LogStorage, MessageLog } from "./log.js";
import type { DeskAnswer } from "./lease_desk.js";
import { COORDINATOR_KEY } from "./lease_rules.js";
import { randomLeaseId } from "./lease_desk.js";
import type { Caller } from "./token_rules.js";
import { isReason, permits } from "./token_rules.js";
import { BROKER_AGENT, type Envelope } from "./protocol.js";
import type { WorkflowInput } from "./workflow_rules.js";
import { type MainOutcome, holdText, mainCommand, redHold } from "./main_result.js";
import { type Blocks, clearLeft, dependencyRefusal, noteLeft, waitsFor, withWaits } from "./queue_order.js";
import { applyRules, cancelPick, cancelTarget, ownReview, rulesView } from "./queue_admin.js";
import {
  QUEUE_TTL_MS,
  RESERVE_MS,
  hardLimitMs,
  mergeQueued,
  mergeSlotHeld,
  queueMax,
  reviewHeld,
  reviewSlotHeld,
  sameEntry,
} from "./queue_invariants.js";
import { awaitsRefresh, clearRefresh, enqueueRefreshed, nextFallback, refreshCommand, sendOrders } from "./queue_refresh.js";
import { queueGauges } from "./queue_gauges.js";
import { recordReview, reviewFields, reviewRefusal, withReviews } from "./review_record.js";
import { type Entry, type Event, type State, emptyState as empty } from "./workflow_state.js";

const fail = (code: string, message: string, status = 409): Omit<DeskAnswer, "messages"> => ({
  status,
  body: { error: { code, message } },
});

export class WorkflowDesk {
  constructor(
    private readonly storage: LogStorage,
    private readonly log: MessageLog,
    private readonly audit: AuditLog | null = null,
  ) {
    storage.sql.exec("CREATE TABLE IF NOT EXISTS workflow_state (id INTEGER PRIMARY KEY, body TEXT NOT NULL)");
  }
  private read(): State {
    const row = this.storage.sql.exec("SELECT body FROM workflow_state WHERE id = 1").toArray()[0];
    const state = row === undefined ? empty() : (JSON.parse(String(row["body"])) as State);
    // Normalize old automatic priorities. Only an explicit admin override sets priority.
    for (const entry of state.entries) entry.priority = entry.override ?? "normal";
    if (state.manual?.hold === false) state.manual = null;
    return state;
  }
  nextExpiry(): number | null {
    const state = this.read(),
      times = state.entries.map((e) => e.expires_at ?? e.reserved_until ?? Date.now() + 60_000),
      fallback = nextFallback(state);
    if (fallback !== null) times.push(fallback);
    return times.length === 0 ? null : Math.min(...times);
  }
  held(agent: string, now: number): number {
    return this.read().entries.filter((e) => e.agent === agent && e.state === "active" && (e.expires_at ?? 0) > now)
      .length;
  }
  snapshot(): unknown {
    const state = this.read();
    return { ...state, entries: this.view(state) };
  }
  gauges(now: number) {
    return queueGauges(this.read(), now);
  }
  /** The entries for a read: `waits_for` (#186) and the review fields of each merge entry (#185), computed now. */
  private view(s: State) {
    return withReviews(
      s.reviews ?? [],
      withWaits(s.entries, (e) => this.blocks(s, e)),
    );
  }
  hasReviews(now: number): boolean {
    return this.read().entries.some((e) => (e.kind === "review" && e.state === "waiting") || reviewHeld(e, now));
  }
  run(
    channel: string,
    input: WorkflowInput,
    caller: Caller,
    now: number,
    legacyReview = false,
    legacyHeld = 0,
    coordinates = false,
  ): DeskAnswer {
    return this.storage.transactionSync(() => {
      const state = this.read();
      const messages: Envelope[] = [];
      const event = (name: string, e?: Entry, reason?: string, extra?: object) => {
        messages.push(
          this.log.append(
            {
              channel,
              from: BROKER_AGENT,
              to: e?.agent ?? "all",
              kind: "event",
              event: name,
              body: JSON.stringify({
                kind: e?.kind,
                key: e?.key,
                reserved_until: e?.reserved_until,
                pr: e?.pr,
                head: e?.head,
                base: e?.base,
                branch: e?.branch,
                after: e?.after,
                left_unmerged: e?.left_unmerged,
                lease_id: e?.lease_id,
                verdict: e?.verdict,
                review_warning: e === undefined ? undefined : reviewFields(state.reviews ?? [], e).review_warning,
                actor: caller.actor,
                reason,
                ...extra,
              }),
              nonce: null,
            },
            now,
          ).message,
        );
      };
      this.refresh(state, now, event);
      const { entry, ...result } = this.command(state, input, caller, now, event, legacyHeld, coordinates);
      sendOrders(state, now, event);
      this.reserve(state, now, event, legacyReview);
      if (entry !== undefined) result.body = { ...entry, ...reviewFields(state.reviews ?? [], entry) };
      this.storage.sql.exec(
        "INSERT INTO workflow_state VALUES (1, ?) ON CONFLICT(id) DO UPDATE SET body = excluded.body",
        JSON.stringify(state),
      );
      return { ...result, messages };
    });
  }
  private refresh(s: State, now: number, event: Event): void {
    s.entries = s.entries.filter((e) => {
      if ((e.expires_at ?? Infinity) <= now) {
        if (e.kind === "merge") noteLeft(s.entries, e.pr);
        event("queue_expired", e);
        return false;
      }
      if ((e.reserved_until ?? Infinity) <= now && e.state === "reserved") {
        // A missed invitation ends the entry: the broker does not renew it, so the entry of a stopped agent
        // cannot stay in the queue (#334). A live agent enqueues again. Only a review entry is reserved.
        event("reservation_expired", e, "not taken in its window");
        return false;
      }
      return true;
    });
    s.entries.sort((a, b) => Number(b.priority === "fix-hold") - Number(a.priority === "fix-hold") || a.id - b.id);
  }
  private reserve(s: State, now: number, event: Event, legacy: boolean): void {
    if (legacy) return;
    const used = s.entries.filter((e) => e.kind === "review" && e.state !== "waiting");
    for (const e of s.entries.filter((e) => e.kind === "review" && e.state === "waiting")) {
      if (used.length >= s.rules.review_limit) break;
      if (reviewSlotHeld(used, e.pr)) continue;
      if (used.filter((other) => other.host === e.host).length >= s.rules.host_limit) continue;
      if (used.filter((other) => other.agent === e.agent).length >= s.rules.agent_limit) continue;
      e.state = "reserved";
      e.reserved_until = now + RESERVE_MS;
      e.lease_id = randomLeaseId();
      used.push(e);
      event("review_ready", e);
    }
  }
  private command(
    s: State,
    i: WorkflowInput,
    c: Caller,
    now: number,
    event: Event,
    legacyHeld: number,
    coordinates: boolean,
  ): Omit<DeskAnswer, "messages"> & { entry?: Entry } {
    const ok = (body: unknown, status = 200) => ({ status, body });
    // An answer with one entry: `run` adds the review fields of a merge entry (#185) after the reservation step.
    const entry = (e: Entry, status = 200) => ({ status, body: e, entry: e });
    const unreviewed = (e: Entry) => reviewRefusal(s.rules.require_clean_review === true, s.reviews ?? [], e);
    const match = (e: Entry) => e.kind === i.kind && e.pr === i.pr && e.head === i.head && e.base === i.base;
    const mine = s.entries.find((e) => sameEntry(e, { ...i, agent: c.agent }));
    if (i.op === "list")
      return ok({
        // Kept from decision 94: the broker does only agent-mode checks (decision 96).
        mode: "agent",
        entries: this.view(s),
        rules: rulesView(s.rules),
        hold: s.manual ?? { hold: false },
        // The post-merge result of each base (#190). `hold` stays the manual hold, as an old client reads it.
        main: s.main ?? [],
      });
    if (i.op === "main_result" || i.op === "main_clear")
      return this.mainChanged(mainCommand((s.main ??= []), i, c, now), c, now, event, i.reason);
    if (i.op === "conflict" || i.op === "refresh_ack") return refreshCommand(s, { ...i, op: i.op }, c.agent, event);
    if (i.op === "rules" || i.op === "priority") {
      // A channel-admin manages tokens only (docs/permissions.md). It must not lift a merge hold.
      if (c.role !== "admin") return fail("forbidden", "only an admin can change rules or priority", 403);
      if (i.op === "rules") {
        // The churn rules (#264) and the entry limits (#334) are stored only when set, as require_clean_review.
        const target = applyRules(s.rules, i);
        event("queue_rules", undefined, i.reason);
        const auditLine = this.audit?.record(c.actor, "queue_rules", target, i.reason, now);
        return { ...ok(rulesView(s.rules)), ...(auditLine === undefined ? {} : { auditLine }) };
      }
      const e = s.entries.find(match);
      if (e === undefined) return fail("not_found", "no queue entry has this PR and head", 404);
      e.override = i.priority;
      e.priority = i.priority ?? "normal";
      s.entries.sort((a, b) => Number(b.priority === "fix-hold") - Number(a.priority === "fix-hold") || a.id - b.id);
      event("queue_priority", e, i.reason);
      return entry(e);
    }
    if (i.op === "hold") {
      // The hold is channel-wide, so only the holder of the one channel key coordinator:main sets and clears it;
      // an admin always can. The role `coordinator` keeps the right for a time (docs/decisions/192-coordinator-lease.md).
      if (!coordinates && !permits(c.role, "force_release"))
        return fail(
          "forbidden",
          `only the holder of the lease ${COORDINATOR_KEY} or an admin can set or clear a merge hold`,
          403,
        );
      // A hold and its clear always say why (docs/permissions.md, row 13). The parser checks it too.
      if (!isReason(i.reason)) return fail("bad_request", "a merge hold needs a reason", 400);
      s.manual = i.hold === false ? null : { hold: true, reason: i.reason };
      event("merge_hold", undefined, i.reason);
      const how = coordinates ? `as holder of ${COORDINATOR_KEY}` : `as ${c.role}`;
      const auditLine = this.audit?.record(
        c.actor,
        "merge_hold",
        `hold ${i.hold ? "on" : "off"} ${how}`,
        i.reason,
        now,
      );
      // A cleared hold answers `{ hold: false }` as `list` does: `coor queue` refuses a JSON null.
      return { ...ok(s.manual ?? { hold: false }), ...(auditLine === undefined ? {} : { auditLine }) };
    }
    if (i.op === "enqueue") {
      if (mine !== undefined) return entry(mine);
      // A new head of a PR whose refresh was ordered replaces the entry in place: it keeps its place (#352).
      const replaced = i.kind === "merge" ? enqueueRefreshed(s, i, c.agent, now, event, unreviewed) : undefined;
      if (replaced !== undefined) return replaced;
      // Each kind has its own count: a full review queue never refuses a merge (#334).
      const max = queueMax(s.rules, i.kind);
      if (s.entries.filter((e) => e.kind === i.kind).length >= max)
        return fail("queue_full", `the ${i.kind} queue of the channel is full (${max} entries)`, 413);
      const refusal = i.after === undefined ? null : dependencyRefusal(s.entries, i.pr ?? 0, i.after);
      if (refusal !== null) return fail("bad_dependency", refusal, 400);
      const e: Entry = {
        id: ++s.serial,
        enqueued_at: now,
        kind: i.kind,
        key: i.kind === "review" ? `review:${i.pr}` : `merge:${i.base}`,
        pr: i.pr ?? 0,
        head: i.head ?? "",
        base: i.base ?? "",
        host: i.host ?? "",
        agent: c.agent,
        state: "waiting",
        priority: "normal",
        ...(i.branch === undefined ? {} : { branch: i.branch }),
        ...(i.after === undefined ? {} : { after: i.after }),
      };
      // One merge entry for each PR. Retrying cannot create two merges.
      if (i.kind === "merge" && mergeQueued(s.entries, e.pr))
        return fail("queue_held", "this PR is already in the merge queue");
      const missing = unreviewed(e);
      if (missing !== null) return fail("review_required", missing);
      s.entries.push(e);
      s.entries.sort((a, b) => Number(b.priority === "fix-hold") - Number(a.priority === "fix-hold") || a.id - b.id);
      event("queue_enqueued", e);
      return entry(e, 201);
    }
    if (i.op === "cancel") {
      const picked = cancelPick(s.entries, i, c, mine);
      if ("error" in picked) return fail(picked.error, picked.message, picked.status);
      const target = picked.target;
      s.entries = s.entries.filter((e) => e !== target);
      if (target.kind === "merge") noteLeft(s.entries, target.pr);
      event("queue_cancelled", target, i.reason);
      const auditLine =
        i.agent === undefined
          ? undefined
          : this.audit?.record(c.actor, "queue_cancel", cancelTarget(target), i.reason, now);
      return { ...entry(target), ...(auditLine === undefined ? {} : { auditLine }) };
    }
    if (i.op === "check" || i.op === "release") {
      // A merge entry can be taken by a different agent than its submitter.
      if (!mine || mine.state !== "active" || mine.lease_id !== i.lease_id)
        return fail("not_holder", "you do not hold this PR, head and lease");
      if (i.op === "check" && mine.kind === "merge" && !this.allowed(s, mine)) return this.holdRefusal(s, mine.base);
      // Fail closed: a changes verdict on the head after the take stops the merge too (#185).
      const missing = i.op === "check" ? unreviewed(mine) : null;
      if (missing !== null) return fail("review_required", missing);
      if (i.op !== "release") return entry(mine);
      s.entries = s.entries.filter((e) => e !== mine);
      if (mine.kind === "merge") clearLeft(s.entries, mine.pr);
      // Only the holder of the active review lease gets here: it records the result of its review (#185).
      if (mine.kind === "review" && i.verdict !== undefined) {
        mine.verdict = i.verdict;
        const record = { pr: mine.pr, head: mine.head, base: mine.base, verdict: i.verdict, agent: c.agent, at: now };
        s.reviews = recordReview(s.reviews ?? [], record, s.entries);
      }
      event("queue_released", mine);
      // A merge release is not always a merge: the result stays, so the same head can queue again.
      return ok({ ...mine, ...reviewFields(s.reviews ?? [], mine) });
    }
    // A next call returns an existing active lease before it takes another entry.
    const active = s.entries.find(
      (e) =>
        e.kind === i.kind &&
        e.agent === c.agent &&
        e.state === "active" &&
        (i.pr === undefined || e.pr === i.pr) &&
        (i.head === undefined || e.head === i.head) &&
        (i.kind === "merge" ? e.base === (i.base ?? "main") : i.base === undefined || e.base === i.base),
    );
    if (active) {
      if (active.kind === "merge" && !this.allowed(s, active)) return this.holdRefusal(s, active.base);
      const missing = unreviewed(active);
      if (missing !== null) return fail("review_required", missing);
      return entry(active);
    }
    let e: Entry | undefined;
    if (i.kind === "review") {
      const asked = s.entries.filter((e) => ownReview(e, c.agent, i));
      // A missed reservation removed the entry (#334): an agent that only polls `next` must not wait forever.
      if (asked.length === 0)
        return fail("not_queued", "you have no review entry for this request: enqueue again", 404);
      e = asked.find((e) => e.state === "reserved");
    } else {
      const base = i.base ?? "main";
      if (mergeSlotHeld(s.entries, base)) return fail("lease_held", "the merge lease of this base is held");
      const allowed = s.entries.filter((e) => e.kind === "merge" && e.base === base && this.allowed(s, e));
      // An entry whose dependency is still queued is skipped; the next eligible entry is served (#186).
      const waiting = allowed.filter((e) => waitsFor(s.entries, e, this.blocks(s, e)).length === 0);
      // With the refresh rule on, a conflicting entry waits for its refresh and the next one is served (#352).
      const ready = waiting.filter((e) => !awaitsRefresh(s, e));
      // With the rule on, an entry without a clean review of its head is skipped too (#185).
      e = ready.find((e) => unreviewed(e) === null);
      if (!e && ready.length > 0)
        return fail("review_required", "no merge entry of this base has a clean review of its head");
      if (!e && waiting.length > 0)
        return fail("queue_wait", "each ready merge entry of this base waits for its refresh (conflicting PR)");
      if (!e && allowed.length > 0)
        return fail("queue_wait", "each merge entry of this base waits for a dependency in the queue");
      if (!e && s.entries.some((entry) => entry.kind === "merge" && entry.base === base))
        return this.holdRefusal(s, base);
    }
    if (!e) return fail("queue_wait", "no queue entry is ready for you");
    if (i.kind === "merge" && ((i.pr !== undefined && i.pr !== e.pr) || (i.head !== undefined && i.head !== e.head)))
      return fail("not_holder", "the requested PR and head are not the next merge entry");
    const held = s.entries.filter((e) => e.state === "active" && e.agent === c.agent).length + legacyHeld;
    if (c.limits !== null && held >= c.limits.leases) return fail("lease_limit", "the token lease limit is full");
    e.agent = c.agent;
    e.state = "active";
    e.lease_id ??= randomLeaseId();
    delete e.reserved_until;
    clearRefresh(e); // the backup accepts the order state only on a waiting entry (review of PR 356)
    e.taken_at = now;
    e.hard_limit = now + hardLimitMs(e.kind);
    e.expires_at = Math.min(now + QUEUE_TTL_MS, e.hard_limit);
    event("queue_taken", e);
    return entry(e, 201);
  }
  /** A manual hold holds each base; a red post-merge result holds its own base (#190). Only `fix-hold` passes. */
  private allowed(s: State, e: Entry): boolean {
    return e.override === "fix-hold" || (!s.manual?.hold && redHold(s.main, e.base) === undefined);
  }
  private holdRefusal(s: State, base: string): Omit<DeskAnswer, "messages"> {
    return fail("merge_hold", holdText(s.manual?.hold === true, s.main, base));
  }
  private mainChanged(o: MainOutcome, c: Caller, now: number, event: Event, reason?: string) {
    if (o.changed === undefined) return { status: o.status, body: o.body };
    event(o.changed.event, undefined, reason, o.changed.record);
    const line = o.changed.audit && this.audit?.record(c.actor, "merge_hold", o.changed.audit, reason, now);
    return { status: o.status, body: o.body, ...(line ? { auditLine: line } : {}) };
  }
  /**
   * The dependencies that block an entry. While the hold is on, a dependency
   * that the hold itself stops does not block a `fix-hold` entry: else the
   * fix could never merge (#186, review of PR 210). Otherwise each queued
   * dependency blocks.
   */
  private blocks(s: State, e: Entry): Blocks {
    if (e.override !== "fix-hold") return () => true;
    return (dependency) => this.allowed(s, dependency as Entry);
  }
  heartbeat(agent: string, now: number): void {
    this.storage.transactionSync(() => {
      const s = this.read();
      for (const e of s.entries)
        if (e.agent === agent && e.state === "active" && (e.expires_at ?? 0) > now)
          e.expires_at = Math.min(Math.max(e.expires_at ?? now, now + QUEUE_TTL_MS), e.hard_limit ?? now);
      this.storage.sql.exec(
        "INSERT INTO workflow_state VALUES (1, ?) ON CONFLICT(id) DO UPDATE SET body = excluded.body",
        JSON.stringify(s),
      );
    });
  }
}
