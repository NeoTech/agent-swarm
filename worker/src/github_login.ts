// Verify OAuth app authorization and repository access with the GitHub REST API (OAuth applications and repositories).

import { type Result, refuse } from "./protocol.js";

export interface LoginEnv {
  COOR_GITHUB_CLIENT_ID?: string;
  COOR_GITHUB_CLIENT_SECRET?: string;
}

export interface GitHubIdentity {
  id: number;
  login: string;
  permission: "push" | "pull";
}

export function githubLogin(value: unknown): value is string {
  return typeof value === "string" && /^[a-z\d](?:[a-z\d-]{0,37}[a-z\d])?$/i.test(value);
}

export function record(value: unknown): Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value) ? (value as Record<string, unknown>) : {};
}

const unavailable = () => refuse(502, "github_unavailable", "GitHub could not verify repository access");
const denied = () => refuse(403, "github_access", "the GitHub account has no verified access to this repository");

export async function verifyGitHub(
  clientId: string,
  secret: string,
  token: string,
  channel: string,
): Promise<Result<GitHubIdentity>> {
  const api = "https://api.github.com";
  const headers = {
    Accept: "application/vnd.github+json",
    "User-Agent": "coor",
    "X-GitHub-Api-Version": "2022-11-28",
  };
  // Use one deadline for the app check and every repository page.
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
    const { id, login } = record(record(authorization)["user"]);
    if (typeof id !== "number" || !Number.isSafeInteger(id) || id <= 0 || !githubLogin(login)) return unavailable();

    // This list includes explicit access only. Public visibility alone does
    // not give access. Use fixed-host page URLs, never a URL from a Link header.
    for (let page = 1; page <= 20; page++) {
      const answer = await fetch(
        `${api}/user/repos?affiliation=owner,collaborator,organization_member&per_page=100&page=${page}`,
        { ...options, headers: { ...headers, Authorization: `Bearer ${token}` } },
      );
      if (!answer.ok) return unavailable();
      const repos: unknown = await answer.json();
      if (!Array.isArray(repos)) return unavailable();
      for (const candidate of repos as unknown[]) {
        const { full_name: name, permissions } = record(candidate);
        if (typeof name !== "string" || name.toLowerCase() !== channel) continue;
        const access = record(permissions);
        if (access["push"] === true) return { ok: true, value: { id, login, permission: "push" } };
        if (access["pull"] === true && access["push"] === false)
          return { ok: true, value: { id, login, permission: "pull" } };
        return denied();
      }
      if (!/;\s*rel="next"/.test(answer.headers.get("Link") ?? "")) return denied();
    }
    return unavailable();
  } catch {
    // Never expose GitHub response content, headers or exception messages.
    return unavailable();
  }
}
