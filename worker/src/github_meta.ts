// Same-origin lease metadata for the web console (issue #394): GitHub REST "Get an issue" and rate-limit docs, WHATWG Fetch, Cloudflare Workers fetch.
import { isAgentChannel } from "./channel_directory.js";
import type { Env } from "./index.js";
import { errorResponse } from "./protocol.js";
import { readLimited } from "./latest_release.js";
import { webCredential, type WebConsoleEnv } from "./web_console.js";
import { BUILD_VERSION } from "./version.js";

export interface GithubMetaEnv extends WebConsoleEnv {
  /** Optional read-only token for public data. Without it the broker asks GitHub with no login. Never logged, never sent to the browser. */
  COOR_GITHUB_TOKEN?: string;
}

/** A good answer is served for five minutes to every tab. */
export const META_TTL_MS = 5 * 60 * 1000;
/** A missing target or a failed lookup is kept one minute. */
export const META_ERROR_TTL_MS = 60 * 1000;
/** After a limit answer without a reset time the lookups pause one minute. */
export const META_MIN_PAUSE_MS = 60 * 1000;
/** A caller does not wait on a shared lookup for longer than this (the request time limit is 5 s). */
export const META_MAX_WAIT_MS = 10 * 1000;
export const MAX_ENTRIES = 500;
const MAX_ANSWER_BYTES = 1024 * 1024;
const TARGET =
  /^\/console\/github\/([A-Za-z0-9][A-Za-z0-9-]{0,38})\/([A-Za-z0-9._-]{1,100})\/issues\/([1-9][0-9]{0,9})$/;

export interface MetaDeps {
  fetch: (input: string, init: RequestInit) => Promise<Response>;
  now: () => number;
  log: (line: string) => void;
}
export interface MetaEntry {
  expires: number;
  status: number;
  body: unknown;
}

/** The numbers of the issues that a PR body closes or names (the same rule as schema/pr-lease-refs.json). */
export function prRefs(body: unknown): number[] {
  const refs: number[] = [];
  if (typeof body !== "string") return refs;
  for (const match of body.matchAll(/\b(?:close[sd]?|fix(?:e[sd])?|resolve[sd]?|refs?):?\s+#([1-9][0-9]{0,9})\b/gi)) {
    const number = Number(match[1]);
    if (!refs.includes(number)) refs.push(number);
    if (refs.length === 10) break;
  }
  return refs;
}

/** Only title, state, labels, the PR flag and the PR refs leave the broker. The issue body does not. */
export function shapeIssue(value: unknown): Record<string, unknown> | null {
  if (typeof value !== "object" || value === null) return null;
  const issue = value as Record<string, unknown>;
  if (typeof issue.title !== "string" || !Array.isArray(issue.labels)) return null;
  const pr = typeof issue.pull_request === "object" && issue.pull_request !== null;
  const labels = (issue.labels as unknown[]).flatMap((label) => {
    const item = label as Record<string, unknown> | null;
    if (typeof item?.name !== "string") return [];
    const color = typeof item.color === "string" && /^[a-f0-9]{6}$/i.test(item.color) ? item.color : null;
    return [{ name: item.name, color }];
  });
  return {
    title: issue.title.slice(0, 300),
    state: issue.state === "closed" ? "closed" : "open",
    pr,
    refs: pr ? prRefs(issue.body) : [],
    labels,
  };
}

const failed = (now: number, status: number, error: string): MetaEntry => ({
  expires: now + META_ERROR_TTL_MS,
  status,
  body: { error },
});
const limited = (until: number): MetaEntry => ({
  expires: 0,
  status: 429,
  body: { error: "rate_limited", retry_at: until },
});

/** One cache for each isolate: one lookup serves every open tab. Concurrent asks share one request. */
export class MetaCache {
  private readonly entries = new Map<string, MetaEntry>();
  private readonly inflight = new Map<string, { started: number; promise: Promise<MetaEntry> }>();
  private pausedUntil = 0;

  constructor(
    private readonly deps: MetaDeps,
    private readonly userAgent: string,
  ) {}

  async read(target: string, token: string | undefined): Promise<MetaEntry> {
    const now = this.deps.now();
    const saved = this.entries.get(target);
    if (saved !== undefined && saved.expires > now) return saved;
    // A limit keeps the last good data (even stale) and says when the next try comes.
    if (this.pausedUntil > now) return saved?.status === 200 ? saved : limited(this.pausedUntil);
    // A shared lookup that runs too long is dropped: the runtime can cancel the I/O of the first request, and then its promise never settles.
    const running = this.inflight.get(target);
    if (running !== undefined && now - running.started < META_MAX_WAIT_MS) return running.promise;
    const lookup = this.lookup(target, saved, token).finally(() => {
      if (this.inflight.get(target)?.promise === lookup) this.inflight.delete(target);
    });
    this.inflight.set(target, { started: now, promise: lookup });
    return lookup;
  }

  private async lookup(target: string, saved: MetaEntry | undefined, token: string | undefined): Promise<MetaEntry> {
    const headers: Record<string, string> = { Accept: "application/vnd.github+json", "User-Agent": this.userAgent };
    if (token) headers.Authorization = `Bearer ${token}`;
    const good = saved?.status === 200 ? saved : undefined;
    let entry: MetaEntry;
    try {
      const answer = await this.deps.fetch(`https://api.github.com/repos/${target}`, {
        headers,
        // The Workers runtime has no mode "error". An answer that points to a different place is not `ok`: a failed lookup.
        redirect: "manual",
        signal: AbortSignal.timeout(5000),
      });
      const now = this.deps.now();
      if (answer.status === 403 || answer.status === 429) {
        await answer.body?.cancel().catch(() => undefined);
        const reset = Number(answer.headers.get("x-ratelimit-reset")) * 1000;
        const retry = answer.headers.get("retry-after");
        // Retry-After is a number of seconds or an HTTP date.
        const retryDate = retry !== null && !/^\d+$/.test(retry) ? Date.parse(retry) : Number.NaN;
        const retryAt =
          retry !== null && /^\d+$/.test(retry)
            ? now + Number(retry) * 1000
            : Number.isFinite(retryDate)
              ? retryDate
              : 0;
        this.pausedUntil = Math.max(now + META_MIN_PAUSE_MS, Number.isFinite(reset) ? reset : 0, retryAt);
        this.deps.log(`coor: GitHub lease metadata paused until ${new Date(this.pausedUntil).toISOString()}`);
        return good ?? limited(this.pausedUntil);
      }
      if (answer.ok) {
        const text = await readLimited(answer, MAX_ANSWER_BYTES);
        const shaped = text === null ? null : shapeIssue(JSON.parse(text));
        entry =
          shaped === null ? failed(now, 502, "bad_gateway") : { expires: now + META_TTL_MS, status: 200, body: shaped };
      } else {
        await answer.body?.cancel().catch(() => undefined);
        if (answer.status === 404 || answer.status === 410) {
          entry = failed(now, 404, "not_found");
        } else {
          // 401 means a wrong or revoked token; 5xx means a GitHub outage. The status code is not a secret.
          this.deps.log(`coor: GitHub lease metadata lookup answered ${answer.status}`);
          entry = good ? { ...good, expires: now + META_ERROR_TTL_MS } : failed(now, 502, "bad_gateway");
        }
      }
    } catch (error) {
      this.deps.log(`coor: GitHub lease metadata lookup failed: ${error instanceof Error ? error.name : "error"}`);
      const now = this.deps.now();
      // A failed lookup keeps the last good data for one more minute.
      entry = good ? { ...good, expires: now + META_ERROR_TTL_MS } : failed(now, 502, "bad_gateway");
    }
    if (this.entries.size >= MAX_ENTRIES && !this.entries.has(target)) {
      const oldest = this.entries.keys().next().value;
      if (oldest !== undefined) this.entries.delete(oldest);
    }
    this.entries.delete(target);
    this.entries.set(target, entry);
    return entry;
  }
}

const shared = new MetaCache(
  { fetch: (input, init) => fetch(input, init), now: () => Date.now(), log: (line) => console.error(line) },
  `coor-broker/${BUILD_VERSION}`,
);

/** `GET /console/github/<owner>/<repo>/issues/<n>`: the signed-in console only, like `/console/channels`. */
export async function githubMeta(
  request: Request,
  env: GithubMetaEnv,
  cache: MetaCache = shared,
  now: () => number = Date.now,
  known: (key: string) => Promise<boolean> = (key) => isAgentChannel(env as Env, key),
): Promise<Response> {
  const caller = await webCredential(request, env);
  if (caller instanceof Response) return caller;
  if (request.method !== "GET") return errorResponse(405, "method_not_allowed", "lease metadata needs GET");
  const url = new URL(request.url);
  if (url.search !== "") return errorResponse(400, "bad_request", "lease metadata takes no query");
  const match = TARGET.exec(url.pathname);
  if (match === null || match[2] === "." || match[2] === "..")
    return errorResponse(400, "bad_request", "the target must be /console/github/<owner>/<repo>/issues/<n>");
  // Only the repositories of the channels that an agent uses.
  if (!(await known(`${match[1]}/${match[2]}`.toLowerCase())))
    return errorResponse(404, "not_found", "no agent uses a channel of this repository");
  const entry = await cache.read(
    `${match[1]}/${match[2]}/issues/${match[3]}`.toLowerCase(),
    env.COOR_GITHUB_TOKEN || undefined,
  );
  const headers = new Headers({ "Cache-Control": "no-store" });
  if (entry.status === 429) {
    const retryAt = (entry.body as { retry_at: number }).retry_at;
    headers.set("Retry-After", String(Math.max(1, Math.ceil((retryAt - now()) / 1000))));
  }
  return Response.json(entry.body, { status: entry.status, headers });
}
