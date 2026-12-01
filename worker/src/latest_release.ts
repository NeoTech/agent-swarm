// Latest published release of the broker repository for the console version marks (issue #159); GitHub REST API "Get the latest release" docs and Cloudflare Workers ExecutionContext.waitUntil docs.
import { clientVersion } from "./client_versions.js";

/** A good answer is used for one hour. */
export const RELEASE_TTL_MS = 60 * 60 * 1000;
/** After a failed lookup, the next try waits five minutes. The last good value stays. */
export const RELEASE_RETRY_MS = 5 * 60 * 1000;
/** One lookup stops after five seconds. */
export const RELEASE_TIMEOUT_MS = 5000;
/** A larger answer is refused. A release answer is a few kilobytes. */
const MAX_ANSWER_BYTES = 1024 * 1024;
export const DEFAULT_RELEASE_REPO = "NeoTech/agent-swarm";

export interface ReleaseDeps {
  fetch: (input: string, init: RequestInit) => Promise<Response>;
  now: () => number;
  userAgent: string;
  log: (line: string) => void;
}

/**
 * The repository to ask, from `COOR_RELEASE_REPO`. `null`: no lookup (`off`).
 * A value that is not `<owner>/<repo>` uses the default repository.
 */
export function releaseRepo(value: string | undefined): string | null {
  if (value === undefined || value === "") return DEFAULT_RELEASE_REPO;
  if (value === "off") return null;
  return /^[A-Za-z0-9](?:[A-Za-z0-9-]{0,38})\/[A-Za-z0-9._-]{1,100}$/.test(value) ? value : DEFAULT_RELEASE_REPO;
}

/** The release version in a GitHub release answer, or the reason it is refused. */
export function releaseVersion(body: unknown): { ok: true; value: string } | { ok: false; reason: string } {
  if (typeof body !== "object" || body === null) return { ok: false, reason: "the answer is not an object" };
  const release = body as Record<string, unknown>;
  if (release["draft"] !== false || release["prerelease"] !== false)
    return { ok: false, reason: "the release is a draft or a prerelease" };
  const tag = release["tag_name"];
  const version = clientVersion(typeof tag === "string" ? tag.replace(/^v/, "") : null);
  if (version === null || version.split("+")[0]?.includes("-"))
    return { ok: false, reason: "the release tag is not a release version" };
  return { ok: true, value: version };
}

/**
 * One cache for each Worker isolate. A read never waits for GitHub: it gives
 * the last good value and starts a refresh when one is due. A failed refresh
 * keeps the last good value.
 */
export class ReleaseCache {
  private repo: string | null = null;
  private value: string | null = null;
  private due = 0;
  private running: Promise<void> | null = null;

  constructor(private readonly deps: ReleaseDeps) {}

  /** The last good version for `repo`, and the refresh that this read started, if any. */
  read(repo: string): { value: string | null; refresh: Promise<void> | null } {
    if (repo !== this.repo) {
      this.repo = repo;
      this.value = null;
      this.due = 0;
    }
    let refresh: Promise<void> | null = null;
    if (this.running === null && this.deps.now() >= this.due) {
      refresh = this.refresh(repo);
      this.running = refresh;
    }
    return { value: this.value, refresh };
  }

  private async refresh(repo: string): Promise<void> {
    let failure: string;
    try {
      const answer = await this.deps.fetch(`https://api.github.com/repos/${repo}/releases/latest`, {
        headers: {
          Accept: "application/vnd.github+json",
          "User-Agent": this.deps.userAgent,
          "X-GitHub-Api-Version": "2022-11-28",
        },
        redirect: "follow",
        signal: AbortSignal.timeout(RELEASE_TIMEOUT_MS),
      });
      const text = answer.ok ? await answer.text() : "";
      if (!answer.ok) failure = `HTTP ${answer.status}`;
      else if (text.length > MAX_ANSWER_BYTES) failure = "the answer is too large";
      else {
        const parsed = releaseVersion(JSON.parse(text) as unknown);
        if (parsed.ok) {
          if (this.repo === repo) {
            this.value = parsed.value;
            this.due = this.deps.now() + RELEASE_TTL_MS;
          }
          return;
        }
        failure = parsed.reason;
      }
    } catch (error) {
      failure = error instanceof Error ? error.name : "unknown error";
    } finally {
      this.running = null;
    }
    if (this.repo === repo) this.due = this.deps.now() + RELEASE_RETRY_MS;
    this.deps.log(`coor: latest release lookup failed: ${failure}; the last good value stays`);
  }
}
