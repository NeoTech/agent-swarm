// Fixed windows that count the calls of one caller in memory; address text per RFC 4291 (IPv6) and the Cloudflare header CF-Connecting-IP.

/** The most callers that one window table keeps. */
const MAX_CALLERS = 4096;

/**
 * Counts calls for each key. Each key has its own window, which starts at its
 * first call. The counts are in memory: a restart starts new windows. When the
 * table is full of open windows, a new key is not counted and not refused.
 */
export class CallerWindow {
  private readonly rows = new Map<string, { start: number; count: number }>();

  constructor(
    private readonly limit: number,
    private readonly windowMs: number,
    private readonly maxCallers = MAX_CALLERS,
  ) {}

  private open(start: number, now: number): boolean {
    // A clock that went back starts a new window.
    return now >= start && now - start < this.windowMs;
  }

  /** The seconds until the key is below the limit again, or 0. */
  wait(key: string, now: number, limit = this.limit): number {
    const row = this.rows.get(key);
    if (row === undefined || !this.open(row.start, now) || row.count < limit) return 0;
    return Math.max(1, Math.ceil((row.start + this.windowMs - now) / 1000));
  }

  /** Count one call of the key. */
  count(key: string, now: number): void {
    const row = this.rows.get(key);
    if (row !== undefined && this.open(row.start, now)) {
      row.count += 1;
      return;
    }
    // A new window goes to the end, so the oldest windows are first.
    this.rows.delete(key);
    if (this.rows.size >= this.maxCallers) {
      for (const [old, { start }] of this.rows) {
        if (this.open(start, now)) break;
        this.rows.delete(old);
      }
      if (this.rows.size >= this.maxCallers) return;
    }
    this.rows.set(key, { start: now, count: 1 });
  }

  /** Take back one counted call of the key. */
  giveBack(key: string, now: number): void {
    const row = this.rows.get(key);
    if (row !== undefined && this.open(row.start, now) && row.count > 0) row.count -= 1;
  }
}

/**
 * The key of the client address of a request. An IPv6 client usually has a
 * whole /64 network, so the key is its first 64 bits. A request with no good
 * address gets the key "".
 */
export function addressKey(request: Request): string {
  const text = (request.headers.get("CF-Connecting-IP") ?? "").toLowerCase();
  if (!/^[0-9a-f:.]{1,45}$/.test(text)) return "";
  if (!text.includes(":")) return text;
  const mapped = /^::ffff:(\d+\.\d+\.\d+\.\d+)$/.exec(text)?.[1];
  if (mapped !== undefined) return mapped;
  const [head = "", tail] = text.split("::");
  const groups = (part: string): string[] => (part === "" ? [] : part.split(":"));
  // An IPv4 tail has the place of two groups.
  const size = (part: string[]): number => part.length + (part.at(-1)?.includes(".") ? 1 : 0);
  const first = groups(head);
  const last = groups(tail ?? "");
  const zeros = tail === undefined ? 0 : Math.max(0, 8 - size(first) - size(last));
  const all = [...first, ...Array<string>(zeros).fill("0"), ...last];
  const network = all.slice(0, 4).map((group) => group.replace(/^0+(?=.)/, ""));
  return `${network.join(":")}::/64`;
}
