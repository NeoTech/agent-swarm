// Durable review reservations and merge leases for issue #82; Cloudflare SQLite transactions and GitHub REST pull request identity.
import type { LogStorage, MessageLog } from "./log.js";
import type { DeskAnswer } from "./lease_desk.js";
import { randomLeaseId } from "./lease_desk.js";
import type { Caller } from "./token_rules.js";
import { permits } from "./token_rules.js";
import { BROKER_AGENT, type Envelope } from "./protocol.js";
import type { WorkflowFacts, WorkflowInput } from "./workflow_rules.js";

interface Entry {
  id: number;
  kind: "review" | "merge";
  key: string;
  pr: number;
  head: string;
  base: string;
  host: string;
  agent: string;
  state: "waiting" | "reserved" | "active";
  priority: "normal" | "fix-hold";
  override?: "normal" | "fix-hold";
  lease_id?: string;
  reserved_until?: number;
  taken_at?: number;
  hard_limit?: number;
  expires_at?: number;
}
interface State {
  entries: Entry[];
  serial: number;
  rules: { review_limit: number; host_limit: number; agent_limit: number };
  manual: { hold: boolean; reason: string } | null;
}
const empty = (): State => ({
  entries: [],
  serial: 0,
  rules: { review_limit: 2, host_limit: 1, agent_limit: 32 },
  manual: null,
});
const fail = (code: string, message: string, status = 409): Omit<DeskAnswer, "messages"> => ({
  status,
  body: { error: { code, message } },
});

export class WorkflowDesk {
  constructor(
    private readonly storage: LogStorage,
    private readonly log: MessageLog,
  ) {
    storage.sql.exec("CREATE TABLE IF NOT EXISTS workflow_state (id INTEGER PRIMARY KEY, body TEXT NOT NULL)");
  }
  private read(): State {
    const row = this.storage.sql.exec("SELECT body FROM workflow_state WHERE id = 1").toArray()[0];
    const state = row === undefined ? empty() : (JSON.parse(String(row["body"])) as State);
    // Older brokers stored a permanent clear. Restore automatic holds on read.
    if (state.manual?.hold === false) state.manual = null;
    return state;
  }
  prs(): number[] {
    return [...new Set(this.read().entries.map((e) => e.pr))];
  }
  nextExpiry(): number | null {
    const entries = this.read().entries;
    return entries.length === 0
      ? null
      : Math.min(...entries.map((e) => e.expires_at ?? e.reserved_until ?? Date.now() + 60_000));
  }
  held(agent: string, now: number): number {
    return this.read().entries.filter((e) => e.agent === agent && e.state === "active" && (e.expires_at ?? 0) > now)
      .length;
  }
  snapshot(): unknown {
    return this.read();
  }
  hasReviews(now: number): boolean {
    return this.read().entries.some(
      (e) => e.kind === "review" && (e.state === "waiting" || (e.expires_at ?? e.reserved_until ?? 0) > now),
    );
  }
  run(
    channel: string,
    input: WorkflowInput,
    caller: Caller,
    now: number,
    facts: WorkflowFacts,
    legacyReview = false,
    legacyHeld = 0,
  ): DeskAnswer {
    return this.storage.transactionSync(() => {
      const state = this.read();
      const messages: Envelope[] = [];
      const event = (name: string, e?: Entry, reason?: string) => {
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
                lease_id: e?.lease_id,
                actor: caller.actor,
                reason,
              }),
              nonce: null,
            },
            now,
          ).message,
        );
      };
      this.refresh(state, now, facts, event);
      const result = this.command(state, input, caller, now, facts, event, legacyHeld);
      this.reserve(state, now, event, legacyReview);
      this.storage.sql.exec(
        "INSERT INTO workflow_state VALUES (1, ?) ON CONFLICT(id) DO UPDATE SET body = excluded.body",
        JSON.stringify(state),
      );
      return { ...result, messages };
    });
  }
  private refresh(s: State, now: number, facts: WorkflowFacts, event: Event): void {
    s.entries = s.entries.filter((e) => {
      const fact = facts.pulls.get(e.pr);
      if (
        fact !== undefined &&
        (!fact.open || fact.head !== e.head || fact.base !== e.base || (e.kind === "merge" && fact.changes))
      ) {
        event("queue_void", e);
        return false;
      }
      if ((e.expires_at ?? Infinity) <= now) {
        event("queue_expired", e);
        return false;
      }
      if ((e.reserved_until ?? Infinity) <= now && e.state === "reserved") {
        // A missed invitation goes to the back. It cannot block the queue forever.
        e.state = "waiting";
        e.id = ++s.serial;
        delete e.reserved_until;
        delete e.lease_id;
        event("reservation_expired", e);
      }
      if (fact !== undefined || facts.mode === "agent")
        e.priority =
          e.override ??
          (fact !== undefined && facts.holds.length > 0 && facts.holds.every((n) => fact.fixes.includes(n))
            ? "fix-hold"
            : "normal");
      return true;
    });
    s.entries.sort((a, b) => Number(b.priority === "fix-hold") - Number(a.priority === "fix-hold") || a.id - b.id);
  }
  private reserve(s: State, now: number, event: Event, legacy: boolean): void {
    if (legacy) return;
    const used = s.entries.filter((e) => e.kind === "review" && e.state !== "waiting");
    for (const e of s.entries.filter((e) => e.kind === "review" && e.state === "waiting")) {
      if (used.length >= s.rules.review_limit) break;
      if (used.some((other) => other.pr === e.pr)) continue;
      if (used.filter((other) => other.host === e.host).length >= s.rules.host_limit) continue;
      if (used.filter((other) => other.agent === e.agent).length >= s.rules.agent_limit) continue;
      e.state = "reserved";
      e.reserved_until = now + 60_000;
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
    facts: WorkflowFacts,
    event: Event,
    legacyHeld: number,
  ): Omit<DeskAnswer, "messages"> {
    const ok = (body: unknown, status = 200) => ({ status, body });
    const match = (e: Entry) => e.kind === i.kind && e.pr === i.pr && e.head === i.head && e.base === i.base;
    const mine = s.entries.find((e) => match(e) && e.agent === c.agent);
    if (i.op === "list")
      return ok({
        mode: facts.mode,
        entries: s.entries,
        rules: s.rules,
        hold: s.manual ?? { hold: facts.holds.length > 0, issues: facts.holds },
      });
    if (i.op === "rules" || i.op === "priority") {
      // A channel-admin manages tokens only (docs/permissions.md). It must not lift a merge hold.
      if (c.role !== "admin") return fail("forbidden", "only an admin can change rules or priority", 403);
      if (i.op === "rules") {
        for (const key of ["review_limit", "host_limit", "agent_limit"] as const)
          if (i[key] !== undefined) s.rules[key] = i[key];
        event("queue_rules", undefined, i.reason);
        return ok(s.rules);
      }
      const e = s.entries.find(match);
      if (e === undefined) return fail("not_found", "no queue entry has this PR and head", 404);
      e.override = i.priority;
      e.priority = i.priority ?? "normal";
      s.entries.sort((a, b) => Number(b.priority === "fix-hold") - Number(a.priority === "fix-hold") || a.id - b.id);
      event("queue_priority", e, i.reason);
      return ok(e);
    }
    if (i.op === "hold") {
      if (!permits(c.role, "force_release"))
        return fail("forbidden", "only a coordinator or admin can set a hold", 403);
      s.manual = i.hold === false ? null : { hold: true, reason: i.reason ?? "" };
      event("merge_hold", undefined, i.reason);
      return ok(s.manual);
    }
    if (i.op === "enqueue") {
      if (mine !== undefined) return ok(mine);
      const fact = i.pr === undefined ? undefined : facts.pulls.get(i.pr);
      if (
        facts.mode === "github" &&
        (!fact || !fact.open || fact.head !== i.head || fact.base !== i.base || (i.kind === "merge" && fact.changes))
      )
        return fail("stale_head", "GitHub does not permit this PR and head");
      if (s.entries.length >= 10) return fail("queue_full", "the channel queue is full", 413);
      const e: Entry = {
        id: ++s.serial,
        kind: i.kind,
        key: i.kind === "review" ? `review:${i.pr}` : `merge:${i.base}`,
        pr: i.pr ?? 0,
        head: i.head ?? "",
        base: i.base ?? "",
        host: i.host ?? "",
        agent: c.agent,
        state: "waiting",
        priority: facts.holds.length > 0 && facts.holds.every((n) => fact?.fixes.includes(n)) ? "fix-hold" : "normal",
      };
      // One merge entry for each PR. Retrying cannot create two merges.
      if (i.kind === "merge" && s.entries.some((other) => other.kind === "merge" && other.pr === e.pr))
        return fail("queue_held", "this PR is already in the merge queue");
      s.entries.push(e);
      s.entries.sort((a, b) => Number(b.priority === "fix-hold") - Number(a.priority === "fix-hold") || a.id - b.id);
      event("queue_enqueued", e);
      return ok(e, 201);
    }
    if (i.op === "cancel") {
      if (!mine) return fail("not_holder", "you have no queue entry for this PR and head");
      if (mine.state === "active") return fail("not_holder", "an active lease needs its lease_id for release");
      s.entries = s.entries.filter((e) => e !== mine);
      event("queue_cancelled", mine);
      return ok(mine);
    }
    if (i.op === "check" || i.op === "release") {
      // A merge entry can be taken by a different agent than its submitter.
      if (!mine || mine.state !== "active" || mine.lease_id !== i.lease_id)
        return fail("not_holder", "you do not hold this PR, head and lease");
      if (i.op === "check" && facts.mode === "github" && !facts.pulls.has(mine.pr))
        return fail("github_unavailable", "GitHub state is not available", 503);
      if (i.op === "check" && mine.kind === "merge" && !this.allowed(s, mine, facts))
        return fail("merge_hold", "the channel has a merge hold");
      if (i.op === "release") {
        s.entries = s.entries.filter((e) => e !== mine);
        event("queue_released", mine);
      }
      return ok(mine);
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
      if (facts.mode === "github" && !facts.pulls.has(active.pr))
        return fail("github_unavailable", "GitHub state is not available", 503);
      if (active.kind === "merge" && !this.allowed(s, active, facts))
        return fail("merge_hold", "the channel has a merge hold");
      return ok(active);
    }
    let e: Entry | undefined;
    if (i.kind === "review")
      e = s.entries.find(
        (e) =>
          e.kind === "review" &&
          e.agent === c.agent &&
          e.state === "reserved" &&
          (i.pr === undefined || e.pr === i.pr) &&
          (i.head === undefined || e.head === i.head) &&
          (i.base === undefined || e.base === i.base),
      );
    else {
      const base = i.base ?? "main";
      if (s.entries.some((e) => e.kind === "merge" && e.base === base && e.state === "active"))
        return fail("lease_held", "the merge lease of this base is held");
      e = s.entries.find((e) => e.kind === "merge" && e.base === base && this.allowed(s, e, facts));
      if (!e && s.entries.some((entry) => entry.kind === "merge" && entry.base === base))
        return fail("merge_hold", "the channel has a merge hold");
    }
    if (!e) return fail("queue_wait", "no queue entry is ready for you");
    if (i.kind === "merge" && ((i.pr !== undefined && i.pr !== e.pr) || (i.head !== undefined && i.head !== e.head)))
      return fail("not_holder", "the requested PR and head are not the next merge entry");
    if (facts.mode === "github" && !facts.pulls.has(e.pr))
      return fail("github_unavailable", "GitHub state is not available", 503);
    const held = s.entries.filter((e) => e.state === "active" && e.agent === c.agent).length + legacyHeld;
    if (c.limits !== null && held >= c.limits.leases) return fail("lease_limit", "the token lease limit is full");
    e.agent = c.agent;
    e.state = "active";
    e.lease_id ??= randomLeaseId();
    delete e.reserved_until;
    e.taken_at = now;
    e.hard_limit = now + (e.kind === "merge" ? 600_000 : 5_400_000);
    e.expires_at = Math.min(now + 900_000, e.hard_limit);
    event("queue_taken", e);
    return ok(e, 201);
  }
  private allowed(s: State, e: Entry, facts: WorkflowFacts): boolean {
    const hold = s.manual?.hold ?? facts.holds.length > 0;
    return !hold || (s.manual?.hold ? e.override === "fix-hold" : e.priority === "fix-hold");
  }
  heartbeat(agent: string, now: number): void {
    this.storage.transactionSync(() => {
      const s = this.read();
      for (const e of s.entries)
        if (e.agent === agent && e.state === "active" && (e.expires_at ?? 0) > now)
          e.expires_at = Math.min(Math.max(e.expires_at ?? now, now + 900_000), e.hard_limit ?? now);
      this.storage.sql.exec(
        "INSERT INTO workflow_state VALUES (1, ?) ON CONFLICT(id) DO UPDATE SET body = excluded.body",
        JSON.stringify(s),
      );
    });
  }
}
type Event = (name: string, entry?: Entry, reason?: string) => void;
