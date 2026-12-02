// The request from the Worker to the channel object: a validated command and the credential, never the client request or its headers (docs/decisions/2-broker-worker.md, entry 2.5; docs/decisions/6-agent-tokens.md, entry 6.4); Cloudflare Durable Objects docs (stub.fetch).

import type { Credential } from "./token_rules.js";

/** The address of the object. Only the path has a meaning. */
export const OBJECT_ORIGIN = "https://channel.internal";
/** The header that carries the credential from the Worker to the object. A client cannot set it: the Worker makes a new request. */
export const AUTH_HEADER = "x-coor-auth";

/** The internal header for a credential. It has the hash of a token and, for a token, the seal key of a console session (#154); never the token. It is not logged. */
export function authHeader(credential: Credential): Record<string, string> {
  return { [AUTH_HEADER]: JSON.stringify(credential) };
}

/** Send a validated command to the channel object. The object finds the caller from the credential. */
export function command(
  stub: DurableObjectStub,
  path: string,
  credential: Credential,
  value: unknown,
): Promise<Response> {
  return stub.fetch(`${OBJECT_ORIGIN}${path}`, {
    method: "POST",
    headers: { "Content-Type": "application/json", ...authHeader(credential) },
    body: JSON.stringify(value),
  });
}
