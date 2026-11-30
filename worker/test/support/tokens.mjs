// Test support for the token routes: a broker with a random admin secret, and helpers that issue, list and revoke. Each secret and each token is made in the test run. No Cloudflare account is used.

import { randomBytes } from "node:crypto";
import { BASE, startBroker } from "./broker.mjs";

/** A random text with the form of a token. The broker never issued it. */
export function fakeToken() {
  return `coor1.${randomBytes(8).toString("hex")}.${randomBytes(32).toString("base64url")}`;
}

/** A new admin secret for one broker of one test run. */
export function newAdminSecret() {
  return `test-admin-${randomBytes(32).toString("base64url")}`;
}

/**
 * Start a broker with an admin secret, as a deployed broker has. `console`
 * collects each line that the Worker writes, so a test can look for a leak.
 */
export async function startTokenBroker(options = {}) {
  const secret = options.secret ?? newAdminSecret();
  const lines = [];
  const collect = (stream) => stream.on("data", (chunk) => lines.push(String(chunk)));
  const mf = await startBroker({
    devAuth: options.devAuth ?? false,
    ...options,
    bindings: { COOR_ADMIN_SECRET: secret },
    stdio: (stdout, stderr) => {
      collect(stdout);
      collect(stderr);
    },
  });
  return { mf, secret, console: () => lines.join("") };
}

/** One call of a token route. `bearer` is the admin secret or a token. */
export async function tokenCall(mf, bearer, { method = "POST", path = "", body, base = BASE, headers = {} } = {}) {
  const res = await mf.dispatchFetch(`${base}/tokens${path}`, {
    method,
    headers: {
      ...(bearer === undefined ? {} : { Authorization: `Bearer ${bearer}` }),
      ...(body === undefined ? {} : { "Content-Type": "application/json" }),
      ...headers,
    },
    ...(body === undefined ? {} : { body: typeof body === "string" ? body : JSON.stringify(body) }),
  });
  return { status: res.status, headers: res.headers, body: await res.json() };
}

/** Issue one token and return the answer body (`token`, `token_id`, ...). Throws if the broker refuses. */
export async function issueToken(mf, bearer, agent, role, extra = {}, options = {}) {
  const res = await tokenCall(mf, bearer, { body: { agent, role, ...extra }, ...options });
  if (res.status !== 201) throw new Error(`issue refused: HTTP ${res.status} ${JSON.stringify(res.body)}`);
  return res.body;
}

export const listTokens = (mf, bearer, options = {}) => tokenCall(mf, bearer, { method: "GET", ...options });
export const revoke = (mf, bearer, target, options = {}) =>
  tokenCall(mf, bearer, { path: "/revoke", body: target, ...options });
