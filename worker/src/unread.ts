// The unread counts of the console snapshot (docs/console.md) with the newest unread numbers in memory, so that a snapshot reads only the new messages (NeoTech/agent-swarm#691); SQLite partial index docs, Cloudflare Durable Objects SQLite storage API docs.
import type { LogStorage } from "./log.js";

/** The counts stop here: the console shows `100+`. */
const LIMIT = 101;
/** With more new messages than this, a new count costs less than the new messages. */
const MAX_FRESH = 1000;
/** The words of the partial index: a query uses the index only with the same words. */
const TEXT = "kind IN ('msg', 'command')";

/** What one agent can read: its addresses and the last message that it read. */
export interface Reader {
  agent: string;
  /** The agent, `all` and its groups. */
  recipients: string[];
  read: number;
}

interface Entry {
  recipients: string;
  read: number;
  /** The newest unread messages, at most LIMIT, oldest first. An older message is read or deleted before a newer one. */
  seqs: number[];
}

/**
 * The unread messages of each agent of the last call. A message only goes in
 * at the new end, and a receipt or the retention only takes messages away at
 * the old end. So the newest LIMIT numbers always give the exact count.
 */
export class UnreadCounts {
  private entries = new Map<string, Entry>();
  /** The sequence number that `entries` includes. */
  private through = 0;

  constructor(private readonly storage: LogStorage) {
    // Only a text message goes into this index, and it has each column of the count. It replaces
    // `messages_recipient`, which had each message. An older broker makes the old index again.
    storage.sql.exec(`CREATE INDEX IF NOT EXISTS messages_unread ON messages (recipient, seq, sender) WHERE ${TEXT}`);
    storage.sql.exec("DROP INDEX IF EXISTS messages_recipient");
  }

  /** The unread count of each reader, at most LIMIT. `last` is the newest message, `purged` the last deleted one. */
  count(readers: Reader[], last: number, purged: number): Map<string, number> {
    if (last < this.through || last - this.through > MAX_FRESH) this.entries.clear();
    const fresh = this.entries.size === 0 || last === this.through ? [] : this.fresh(last);
    const shared = new Map<string, { seq: number; sender: string }[]>();
    const entries = new Map<string, Entry>();
    for (const { agent, recipients, read } of readers) {
      const key = JSON.stringify(recipients);
      const floor = Math.max(read, purged);
      const old = this.entries.get(agent);
      let seqs: number[];
      if (old?.recipients === key && read >= old.read) {
        const added = fresh.flatMap((row) =>
          row.sender === agent ? [] : recipients.filter((name) => name === row.recipient).map(() => row.seq),
        );
        seqs = [...old.seqs, ...added].filter((seq) => seq > floor);
      } else {
        seqs = recipients.flatMap((name) => this.newest(agent, name, floor, shared)).sort((a, b) => a - b);
      }
      entries.set(agent, { recipients: key, read, seqs: seqs.slice(-LIMIT) });
    }
    this.entries = entries;
    this.through = last;
    return new Map([...entries].map(([agent, entry]) => [agent, entry.seqs.length]));
  }

  /** The text messages after the last call, oldest first. */
  private fresh(last: number): { seq: number; sender: string; recipient: string }[] {
    return this.storage.sql
      .exec(
        `SELECT seq, sender, recipient FROM messages WHERE seq > ? AND seq <= ? AND ${TEXT} ORDER BY seq`,
        this.through,
        last,
      )
      .toArray()
      .map((row) => ({
        seq: Number(row["seq"]),
        sender: String(row["sender"]),
        recipient: String(row["recipient"]),
      }));
  }

  /** The newest unread messages of one address, at most LIMIT. The agents share one read of `all` and of a group. */
  private newest(
    agent: string,
    recipient: string,
    floor: number,
    shared: Map<string, { seq: number; sender: string }[]>,
  ): number[] {
    if (recipient !== agent) {
      let rows = shared.get(recipient);
      if (rows === undefined) {
        rows = this.storage.sql
          .exec(
            `SELECT seq, sender FROM messages WHERE recipient = ? AND ${TEXT} ORDER BY seq DESC LIMIT ?`,
            recipient,
            LIMIT,
          )
          .toArray()
          .map((row) => ({ seq: Number(row["seq"]), sender: String(row["sender"]) }));
        shared.set(recipient, rows);
      }
      const complete = rows.length < LIMIT || (rows.at(-1)?.seq ?? 0) <= floor;
      // An own message takes a place in a full list, so that agent needs its own read.
      if (complete || rows.every((row) => row.sender !== agent))
        return rows.filter((row) => row.seq > floor && row.sender !== agent).map((row) => row.seq);
    }
    return this.storage.sql
      .exec(
        `SELECT seq FROM messages WHERE recipient = ? AND seq > ? AND ${TEXT} AND sender != ? ORDER BY seq DESC LIMIT ?`,
        recipient,
        floor,
        agent,
        LIMIT,
      )
      .toArray()
      .map((row) => Number(row["seq"]));
  }
}
