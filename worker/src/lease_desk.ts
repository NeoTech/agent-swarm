// Lease service of one channel: each lease change and its `lease` message are one transaction; answers and messages by docs/protocol.md (sections 7 to 9, 11); design from NeoTech/agent-swarm#11 (Research 4/7).

import type { LogStorage, MessageLog } from "./log.js";
import { COORDINATOR_KEY, type TakeInput } from "./lease_rules.js";
import type { AuditLog } from "./audit.js";
import { LeaseCycles } from "./lease_churn.js";
import { endForms, expiredText, info, linkNote, linkText, names, refusal, releasedText } from "./lease_text.js";
import { type LeaseRow, LeaseTable, type LeaseTimes } from "./lease_table.js";
import type { NextInput } from "./next_rules.js";
import { BROKER_AGENT, type Envelope, type LeaseInfo, MAX_LEASES, OVERLAP_EVENT } from "./protocol.js";
import { appendFirst, checkStorable } from "./stored_text.js";

/** The HTTP answer of a lease call, and the new messages that the channel must send to its readers. */
export interface DeskAnswer {
  status: number;
  body: unknown;
  messages: Envelope[];
  auditLine?: string;
}

const LEASE_ID_CHARS = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_-";

/** A random lease id: 16 characters of `A-Z a-z 0-9 _ -` from the Web Crypto generator. */
export function randomLeaseId(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  let id = "";
  for (const byte of bytes) id += LEASE_ID_CHARS[byte & 63];
  return id;
}

export class LeaseDesk {
  private readonly table: LeaseTable;
  private readonly cycles: LeaseCycles;

  constructor(
    private readonly storage: LogStorage,
    private readonly log: MessageLog,
    times: LeaseTimes,
    private readonly audit: AuditLog,
    newId: () => string = randomLeaseId,
  ) {
    this.table = new LeaseTable(storage, times, newId);
    this.cycles = new LeaseCycles(storage);
  }

  /** The earliest expiry time of a lease, or null. The channel sets its alarm from this. */
  nextExpiry(): number | null {
    return this.table.nextExpiry();
  }

  /** True if `holder` has the live lease of exactly this key. */
  holds(key: string, holder: string, now: number): boolean {
    return this.table.holds(key, holder, now);
  }

  /**
   * Run one lease call. The lease change and its messages are written together or not at all.
   *
   * Nested transactions: this `transactionSync` holds those of the lease
   * table (take, release, heartbeat, list and, in them, expire) and of the
   * log (append). That is three levels. Source: the Cloudflare documentation
   * of the SQLite storage API of Durable Objects, `transactionSync`
   * (https://developers.cloudflare.com/durable-objects/api/sqlite-storage-api/).
   * The tests in worker/test/leases.test.mjs run these nested calls in
   * workerd. Read that page again when the workerd or Miniflare version
   * changes. If a runtime refuses a nested call, those tests fail: then keep
   * this outer transaction and make the inner calls plain functions.
   */
  private call(
    channel: string | null,
    now: number,
    work: (write: Writer, end: EndWriter) => Omit<DeskAnswer, "messages">,
  ): DeskAnswer {
    return this.storage.transactionSync(() => {
      const messages: Envelope[] = [];
      const name = (): string => {
        const known = channel ?? this.log.channelName();
        if (known === null) throw new Error("lease desk: a lease has no channel name");
        return known;
      };
      const write: Writer = (from, to, body, extra) => {
        const stored = this.log.append({ channel: name(), from, to, body, nonce: null, ...extra }, now);
        messages.push(stored.message);
      };
      // The end of a lease is final: a text that the log does not store never keeps the lease (`endForms`).
      const end: EndWriter = (from, body, lease) => {
        const message = { channel: name(), from, to: "all", nonce: null, kind: "lease" as const };
        const forms = endForms(body, lease).map((form) => ({ ...message, ...form }));
        const stored = appendFirst(this.log, forms, now);
        if (stored !== null) messages.push(stored);
      };
      const answer = work(write, end);
      return { ...answer, messages };
    });
  }

  private writeExpired(end: EndWriter, expired: LeaseRow[]): void {
    for (const lease of expired) end(BROKER_AGENT, expiredText(lease.key, lease.holder), info(lease, "expire"));
  }

  /**
   * `maxHeld` is the lease limit of the token of the holder (docs/protocol.md, section 13), or null for no limit.
   * `by`: the bridge takes for a `github:<login>` holder (NeoTech/agent-swarm#202). Its agent sends the messages,
   * and its limit counts each lease that `counts` names. It sends the full link on each take, so a null clears it.
   */
  take(
    channel: string,
    holder: string,
    input: TakeInput,
    now: number,
    maxHeld: number | null = null,
    by?: { actor: string; counts: (holder: string) => boolean; exactLink: boolean },
  ): DeskAnswer {
    const from = by?.actor ?? holder;
    const counted = by?.counts ?? ((other: string) => other === holder);
    return this.call(channel, now, (write, end) => {
      // A confirmation of a start never takes a key (#589): it gets the answer of the table, not the limit.
      if (maxHeld !== null && input.started !== true) {
        // The count and the take are in one transaction.
        const live = this.table.list(now);
        this.writeExpired(end, live.expired);
        const mine = live.leases.filter((lease) => counted(lease.holder) && lease.key !== COORDINATOR_KEY);
        // A key that has a holder gets the usual answer of the take: a renewal, or `lease_held`.
        // The coordinator lease is outside the limit: the coordinator also works issues (NeoTech/agent-swarm#192).
        if (
          input.key !== COORDINATOR_KEY &&
          mine.length >= maxHeld &&
          !live.leases.some((lease) => lease.key === input.key)
        ) {
          return {
            status: 409,
            body: refusal("lease_limit", `the token of ${holder} can hold ${maxHeld} leases: release one first`),
          };
        }
      }
      const outcome = this.table.take({ ...input, holder, exactLink: by?.exactLink === true }, now);
      this.writeExpired(end, outcome.expired);
      if (outcome.status === "full") {
        return { status: 413, body: refusal("too_large", `the channel has ${MAX_LEASES} live leases`) };
      }
      if (outcome.status === "not_found") {
        const text = `no live lease has the key ${input.key}: a confirmation of a start does not take a key (#589)`;
        return { status: 404, body: refusal("not_found", text) };
      }
      const lease = outcome.lease;
      if (outcome.status === "held") {
        const until = new Date(lease.expires_ms).toISOString();
        return { status: 409, body: refusal("lease_held", `${lease.holder} holds ${lease.key} until ${until}`, lease) };
      }
      if (outcome.status === "differs") {
        const text = `you hold ${lease.key} with a different kind, pull request or module list: release it first`;
        return { status: 409, body: refusal("lease_differs", text, lease) };
      }
      if (outcome.status === "renewed") return { status: 200, body: info(lease, "take") };
      if (outcome.status === "started") {
        const started = info(lease, "take");
        write(from, "all", `${holder} started ${lease.key}${linkNote(lease)}`, { kind: "lease", lease: started });
        return { status: 200, body: started };
      }
      if (outcome.status === "linked") {
        // A new link is in the log, so that the next agent finds it when this one stops (NeoTech/agent-swarm#188).
        const linked = info(lease, "take");
        write(from, "all", `${holder} linked ${lease.key} to ${linkText(lease)}`, { kind: "lease", lease: linked });
        return { status: 200, body: linked };
      }
      // The key is checked in the form in which the end of the lease stores it. A renewal has no check: an older broker
      // can have a key that this refuses.
      checkStorable(expiredText(lease.key, holder), releasedText(lease.key, holder));
      const taken = info(
        lease,
        "take",
        outcome.overlap.map((other) => other.key),
      );
      const what =
        lease.key === "review"
          ? `${lease.key} for pull request ${lease.pr}`
          : `${lease.key} (${lease.kind})${linkNote(lease)}`;
      const startBy = lease.start_ms === null ? "" : `, to start by ${new Date(lease.start_ms).toISOString()}`;
      write(from, "all", `${holder} took ${what}${startBy}`, { kind: "lease", lease: taken });
      // The overlap warning: one line for the new holder and one for each other holder. It is not a refusal.
      if (outcome.overlap.length > 0) {
        const theirs = outcome.overlap.map((other) => `${other.key} (${other.holder})`);
        write(BROKER_AGENT, holder, `warning: the modules of your lease ${lease.key} overlap ${names(theirs)}`, {
          kind: "event",
          event: OVERLAP_EVENT,
        });
        const byHolder = new Map<string, string[]>();
        for (const other of outcome.overlap)
          byHolder.set(other.holder, [...(byHolder.get(other.holder) ?? []), other.key]);
        for (const [other, keys] of byHolder) {
          write(
            BROKER_AGENT,
            other,
            `warning: ${holder} took ${lease.key} with modules that overlap your lease ${names(keys)}`,
            {
              kind: "event",
              event: OVERLAP_EVENT,
            },
          );
        }
      }
      return { status: 201, body: taken };
    });
  }

  /**
   * The dispatcher route: the first free candidate becomes a lease of the
   * caller, with its `take` message. `maxHeld` is the lease limit of the
   * token, as for a take. A repeat of a known `nonce` gets its lease, also at
   * the limit, so a retry after a lost answer never takes a second issue.
   */
  next(channel: string, holder: string, input: NextInput, now: number, maxHeld: number | null = null): DeskAnswer {
    return this.call(channel, now, (write, end) => {
      if (maxHeld !== null) {
        // The count and the pick are in one transaction.
        const live = this.table.list(now);
        this.writeExpired(end, live.expired);
        const mine = live.leases.filter((lease) => lease.holder === holder && lease.key !== COORDINATOR_KEY);
        if (mine.length >= maxHeld && !mine.some((lease) => lease.pick === input.nonce)) {
          return {
            status: 409,
            body: refusal("lease_limit", `the token of ${holder} can hold ${maxHeld} leases: release one first`),
          };
        }
      }
      const outcome = this.table.next({ ...input, holder }, now);
      this.writeExpired(end, outcome.expired);
      if (outcome.status === "full") {
        return { status: 413, body: refusal("too_large", `the channel has ${MAX_LEASES} live leases`) };
      }
      if (outcome.status === "none") {
        const text = `no candidate is free: ${outcome.leased.length} have a lease and ${outcome.laneFull.length} are in a lane that is full`;
        return {
          status: 409,
          body: { ...refusal("no_candidate", text), skipped: { leased: outcome.leased, lane_full: outcome.laneFull } },
        };
      }
      const lease = outcome.lease;
      if (outcome.status === "repeat") return { status: 200, body: info(lease, "take") };
      const taken = info(lease, "take");
      write(
        holder,
        "all",
        `${holder} took ${lease.key} (${lease.kind}) from the pick order, lane ${lease.lane ?? "none"}`,
        { kind: "lease", lease: taken },
      );
      return { status: 201, body: taken };
    });
  }

  /**
   * `force`: the caller has a role that can release the lease of a different
   * agent (null: it has not). The message names the two agents and the
   * reason. A role that needs a reason and gives none releases nothing.
   * `reason`: why the holder releases its own lease (issue #264), or null. An old client sends none.
   * `leaseId`: the lease that the caller means, or null for "the live lease of the key" (#566).
   */
  release(
    channel: string,
    caller: string,
    key: string,
    now: number,
    force: ForcedRelease | null = null,
    by?: { actor: string; reason: string | null },
    reason: string | null = null,
    leaseId: string | null = null,
  ): DeskAnswer {
    // `by`: the bridge ends the lease of its `github:<login>` holder (NeoTech/agent-swarm#202). `caller` is that holder.
    const from = by?.actor ?? caller;
    const own = by?.reason ?? reason;
    const note = own == null ? "" : ` (${own})`;
    return this.call(channel, now, (write, end) => {
      const outcome = this.table.release(
        key,
        caller,
        now,
        force === null ? false : force.needsReason && force.reason === null ? "needs_reason" : true,
        leaseId,
      );
      this.writeExpired(end, outcome.expired);
      if (outcome.status === "needs_reason") {
        const text = `${outcome.lease.holder} holds ${key}: a forced release by a coordinator needs a reason ("?reason=<text>")`;
        return { status: 400, body: refusal("bad_request", text, outcome.lease) };
      }
      if (outcome.status === "changed") {
        const text = `the lease of ${key} is not the one of the lease_id: ${outcome.lease.holder} holds a different one, and it stays`;
        return { status: 409, body: refusal("lease_changed", text, outcome.lease) };
      }
      if (outcome.status === "not_found") {
        return { status: 404, body: refusal("not_found", `no live lease has the key ${key}`) };
      }
      if (outcome.status === "not_holder") {
        return {
          status: 403,
          body: refusal(
            "not_holder",
            `${outcome.lease.holder} holds ${key}: only the holder can release it`,
            outcome.lease,
          ),
        };
      }
      const released = info(outcome.lease, "release");
      const forced = outcome.lease.holder !== caller;
      const why = force?.reason ?? null;
      // Issue #264: the release reason is in the event, and each hold is one cycle of the churn record.
      const stated = forced ? why : own;
      if (stated !== null) released.reason = stated;
      this.cycles.record(key, outcome.lease.holder, outcome.lease.taken_ms, now, stated);
      // A forced release is in the channel log and in the broker log with the actor and the reason (NeoTech/agent-swarm#19, item 3; docs/permissions.md, section 5).
      const auditLine = forced
        ? this.audit.record(
            force?.actor ?? caller,
            "forced_release",
            `lease ${key} of ${outcome.lease.holder}`,
            why,
            now,
          )
        : undefined;
      const how = why === null ? "(forced release)" : `(forced release: ${why})`;
      const text = releasedText(key, caller);
      end(from, forced ? `${text} of ${outcome.lease.holder} ${how}` : `${text}${note}`, released);
      return { status: 200, body: released, auditLine };
    });
  }

  /** Renew each lease of the caller. `channel` is null on the WebSocket: then the log gives the name. */
  heartbeat(channel: string | null, caller: string, now: number): DeskAnswer {
    return this.call(channel, now, (write, end) => {
      const result = this.table.heartbeat(caller, now);
      this.writeExpired(end, result.expired);
      return {
        status: 200,
        body: { leases: result.leases.map((lease) => info(lease, "take")), now: new Date(now).toISOString() },
      };
    });
  }

  list(channel: string | null, now: number): DeskAnswer {
    return this.call(channel, now, (write, end) => {
      const result = this.table.list(now);
      this.writeExpired(end, result.expired);
      return {
        status: 200,
        body: { leases: result.leases.map((lease) => info(lease, "take")), now: new Date(now).toISOString() },
      };
    });
  }

  /** Delete the expired leases and write one `expire` message for each. The alarm calls this. */
  expire(now: number): Envelope[] {
    return this.call(null, now, (write, end) => {
      this.writeExpired(end, this.table.expire(now));
      return { status: 200, body: null };
    }).messages;
  }
}

/** The forced release of a caller with the role `coordinator` or `admin`. */
export interface ForcedRelease {
  /** The actor name of the caller for the audit line: the agent and its token id. */
  actor: string;
  /** Why the caller ends the lease of a different agent, or null. */
  reason: string | null;
  /** True for a coordinator: it must give a reason. An admin can give one. */
  needsReason: boolean;
}

type Writer = (
  from: string,
  to: string,
  body: string,
  extra: { kind: "lease"; lease: LeaseInfo } | { kind: "event"; event: string },
) => void;

/** Write the message that a lease ended. It never fails because of a text. */
type EndWriter = (from: string, body: string, lease: LeaseInfo) => void;
