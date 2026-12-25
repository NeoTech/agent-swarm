// Verify OAuth app authorization and repository access with the GitHub REST API (OAuth applications and repositories).

import { type Result, refuse } from "./protocol.js";

export interface LoginEnv {
  COOR_GITHUB_CLIENT_ID?: string;
  COOR_GITHUB_CLIENT_SECRET?: string;
}

export interface GitHubIdentity {
  id: number;
  login: string;
  /** `public`: read access to a public repository only, which each account has (#336). */
  permission: "admin" | "maintain" | "push" | "pull" | "public";
  /** When the access token ends (ms), from the app check. Absent for a token with no expiry (#381). */
  expiresAt?: number;
}

export function githubLogin(value: unknown): value is string {
  return typeof value === "string" && /^[a-z\d](?:[a-z\d-]{0,37}[a-z\d])?$/i.test(value);
}

export function record(value: unknown): Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value) ? (value as Record<string, unknown>) : {};
}

const unavailable = () => refuse(502, "github_unavailable", "GitHub could not verify repository access");
const denied = () => refuse(403, "github_access", "the GitHub account has no verified access to this repository");

/** `onAccount` gets the account of the token before the repository check, so also for a login that is then refused. */
export async function verifyGitHub(
  clientId: string,
  secret: string,
  token: string,
  channel: string,
  onAccount?: (id: number) => void,
): Promise<Result<GitHubIdentity>> {
  const api = "https://api.github.com";
  const headers = {
    Accept: "application/vnd.github+json",
    "User-Agent": "coor",
    "X-GitHub-Api-Version": "2022-11-28",
  };
  // Use one deadline for the app check and the repository check.
  const options = { redirect: "manual" as const, signal: AbortSignal.timeout(15_000) };
  try {
    const checked = await fetch(`${api}/applications/${clientId}/token`, {
      ...options,
      method: "POST",
      headers: {
        ...headers,
        Authorization: `Basic ${btoa(`${clientId}:${secret}`)}`,
        "Content-Type": "application/json",
      },
      body: JSON.stringify({ access_token: token }),
    });
    if (checked.status === 404)
      return refuse(401, "github_token", "GitHub did not accept the token for this OAuth app");
    if (!checked.ok) return unavailable();
    const authorization: unknown = await checked.json();
    const { user, expires_at: expiry } = record(authorization);
    const { id, login } = record(user);
    if (typeof id !== "number" || !Number.isSafeInteger(id) || id <= 0 || !githubLogin(login)) return unavailable();
    onAccount?.(id);

    // Use the user token so permissions describe this account, not the app.
    // Never follow a repository rename or transfer to a different channel.
    const answer = await fetch(`${api}/repos/${channel}`, {
      ...options,
      headers: { ...headers, Authorization: `Bearer ${token}` },
    });
    // A rate limit is no answer, not a loss of access (GitHub REST API rate limit docs).
    if (
      answer.status === 429 ||
      (answer.status === 403 &&
        (answer.headers.get("x-ratelimit-remaining") === "0" || answer.headers.get("retry-after") !== null))
    )
      return unavailable();
    if (answer.status === 403 || answer.status === 404) return denied();
    if (!answer.ok) return unavailable();
    const repository: unknown = await answer.json();
    const { full_name: name, permissions, private: privateRepo } = record(repository);
    if (typeof name !== "string" || name.toLowerCase() !== channel) return denied();
    const access = record(permissions);
    const ends = typeof expiry === "string" ? Date.parse(expiry) : NaN;
    const found = (permission: GitHubIdentity["permission"]): Result<GitHubIdentity> => ({
      ok: true,
      value: { id, login, permission, ...(Number.isFinite(ends) ? { expiresAt: ends } : {}) },
    });
    if (access["admin"] === true) return found("admin");
    if (access["maintain"] === true) return found("maintain");
    if (access["push"] === true) return found("push");
    // Public visibility gives pull=true to everyone. Only a private repository
    // response proves read access when the account cannot push.
    if (privateRepo === true && access["pull"] === true && access["push"] === false) return found("pull");
    // Read access to a public repository gives no access by itself. An admin must approve the account (#336).
    if (privateRepo === false && access["pull"] === true && access["push"] === false) return found("public");
    return denied();
  } catch {
    // Never expose GitHub response content, headers or exception messages.
    return unavailable();
  }
}
