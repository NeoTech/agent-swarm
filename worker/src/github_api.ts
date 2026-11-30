// GitHub App JWT, installation token, and issue requests from the GitHub REST API and GitHub App authentication docs.

import type { GitHubEnv } from "./github_webhook.js";
import { positiveInt, record } from "./github_webhook.js";

const API = "https://api.github.com";
const utf8 = new TextEncoder();

function base64url(bytes: Uint8Array): string {
  return btoa(Array.from(bytes, (byte) => String.fromCharCode(byte)).join(""))
    .replace(/=/g, "")
    .replace(/\+/g, "-")
    .replace(/\//g, "_");
}

interface AppOptions {
  app: number;
  installation: string;
  privateKey: string;
}

export function appOptions(env: GitHubEnv): AppOptions | null {
  const appId = env.COOR_GITHUB_APP_ID ?? "";
  const installation = env.COOR_GITHUB_INSTALLATION_ID ?? "";
  const privateKey = env.COOR_GITHUB_PRIVATE_KEY;
  if (!appId && !installation && !privateKey) return null;
  const app = Number(appId);
  if (!/^\d+$/.test(appId) || !positiveInt(app) || !/^[1-9]\d{0,15}$/.test(installation) || !privateKey) {
    console.error("coor: incomplete GitHub App configuration");
    return null;
  }
  return { app, installation, privateKey };
}

export class GitHubApi {
  private signingKey?: CryptoKey;
  private token?: { value: string; expires: number };

  constructor(
    private readonly repo: string,
    private readonly options: AppOptions,
    private readonly readPulls = false,
  ) {}

  get appId(): number {
    return this.options.app;
  }

  private async jwt(now: number): Promise<string> {
    if (this.signingKey === undefined) {
      const pem = /^\s*-----BEGIN PRIVATE KEY-----\s+([\s\S]+?)\s+-----END PRIVATE KEY-----\s*$/.exec(
        this.options.privateKey,
      )?.[1];
      if (pem === undefined) throw new Error("GitHub App key must be PKCS#8 PEM");
      const bytes = Uint8Array.from(atob(pem.replace(/\s/g, "")), (char) => char.charCodeAt(0));
      this.signingKey = await crypto.subtle.importKey(
        "pkcs8",
        bytes,
        { name: "RSASSA-PKCS1-v1_5", hash: "SHA-256" },
        false,
        ["sign"],
      );
    }
    const seconds = Math.floor(now / 1000);
    const header = base64url(utf8.encode(JSON.stringify({ alg: "RS256", typ: "JWT" })));
    const payload = base64url(
      utf8.encode(JSON.stringify({ iat: seconds - 60, exp: seconds + 540, iss: String(this.options.app) })),
    );
    const input = `${header}.${payload}`;
    const signature = await crypto.subtle.sign("RSASSA-PKCS1-v1_5", this.signingKey, utf8.encode(input));
    return `${input}.${base64url(new Uint8Array(signature))}`;
  }

  private request(path: string, token: string, method: string, body?: unknown): Promise<Response> {
    return fetch(API + path, {
      method,
      redirect: "manual",
      headers: {
        Authorization: `Bearer ${token}`,
        Accept: "application/vnd.github+json",
        "Content-Type": "application/json",
        "X-GitHub-Api-Version": "2022-11-28",
        "User-Agent": "coor",
      },
      body: body === undefined ? undefined : JSON.stringify(body),
      signal: AbortSignal.timeout(5000),
    });
  }

  private async accessToken(): Promise<string> {
    const now = Date.now();
    if (this.token !== undefined && this.token.expires > now + 60_000) return this.token.value;
    const response = await this.request(
      `/app/installations/${this.options.installation}/access_tokens`,
      await this.jwt(now),
      "POST",
      {
        repositories: [this.repo.split("/")[1]],
        permissions: {
          issues: this.readPulls ? "read" : "write",
          ...(this.readPulls ? { pull_requests: "read" } : {}),
        },
      },
    );
    if (!response.ok) return rejectResponse(response);
    const result = record(await response.json());
    const value = result?.["token"];
    const expiry = result?.["expires_at"];
    const expires = typeof expiry === "string" ? Date.parse(expiry) : NaN;
    if (typeof value !== "string" || !value || !Number.isFinite(expires) || expires <= now)
      throw new Error("GitHub did not give an installation token");
    this.token = { value, expires };
    return value;
  }

  async issue(path: string, method = "GET", body?: unknown): Promise<Response> {
    const response = await this.request(`/repos/${this.repo}/issues${path}`, await this.accessToken(), method, body);
    if (response.status === 401) this.token = undefined;
    if (response.ok || response.status === 404) return response;
    return rejectResponse(response);
  }

  async pull(path: string, deadline = Infinity): Promise<Response> {
    if (Date.now() >= deadline) throw new Error("GitHub read budget expired");
    const response = await this.request(`/repos/${this.repo}/pulls${path}`, await this.accessToken(), "GET");
    if (response.status === 401) this.token = undefined;
    if (response.ok || response.status === 404) return response;
    return rejectResponse(response);
  }

  async *pullItems(path: string, deadline = Infinity): AsyncGenerator<Record<string, unknown>> {
    for (let page = 1; ; page++) {
      const response = await this.pull(`${path}?per_page=100&page=${page}`, deadline);
      if (!response.ok) return rejectResponse(response);
      const more = /rel="next"/.test(response.headers.get("Link") ?? "");
      const values: unknown = await response.json();
      if (!Array.isArray(values)) throw new Error("bad GitHub review list");
      for (const value of values) {
        const item = record(value);
        if (item === null) throw new Error("bad GitHub review");
        yield item;
      }
      if (!more) return;
    }
  }

  async *items(path: string, allowMissing = false, deadline = Infinity): AsyncGenerator<Record<string, unknown>> {
    const join = path.includes("?") ? "&" : "?";
    for (let page = 1; ; page++) {
      if (Date.now() >= deadline) throw new Error("GitHub read budget expired");
      const response = await this.issue(`${path}${join}per_page=100&page=${page}`);
      if (allowMissing && response.status === 404) {
        await response.body?.cancel();
        return;
      }
      if (!response.ok) return rejectResponse(response);
      const more = /rel="next"/.test(response.headers.get("Link") ?? "");
      const items: unknown = await response.json();
      if (!Array.isArray(items)) throw new Error("bad GitHub list");
      for (const value of items) {
        const item = record(value);
        if (item === null) throw new Error("bad GitHub list item");
        yield item;
      }
      if (!more) return;
    }
  }
}

async function rejectResponse(response: Response): Promise<never> {
  await response.body?.cancel();
  throw new GitHubHttpError(response.status);
}

export class GitHubHttpError extends Error {
  constructor(readonly status: number) {
    super(`GitHub HTTP ${status}`);
  }
}
