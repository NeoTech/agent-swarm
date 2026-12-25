// Test support: a broker with GitHub login on and a mock GitHub REST API, for the access of outside accounts (#336). Moved out of access_requests.test.mjs for NeoTech/agent-swarm#642 with the option `persist`.

import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { Response } from "miniflare";

import { BASE, startBroker } from "./broker.mjs";
import { newAdminSecret } from "./tokens.mjs";

export const channel = BASE.replace("http:", "https:");
const client = "testclient";
const random = () => randomBytes(24).toString("hex");

/** A broker with GitHub login on. Each GitHub token maps to one account; `repo` is the repository answer. */
export async function outsideBroker(t, options = {}) {
  const secret = newAdminSecret();
  const appSecret = random();
  const users = new Map();
  const repo = { private: false, permissions: { pull: true, push: false, maintain: false, admin: false } };
  const lines = [];
  const collect = (stream) => stream.on("data", (chunk) => lines.push(String(chunk)));
  const mf = await startBroker({
    ...options,
    devAuth: false,
    bindings: { COOR_ADMIN_SECRET: secret, COOR_GITHUB_CLIENT_ID: client, COOR_GITHUB_CLIENT_SECRET: appSecret },
    stdio: (out, err) => {
      collect(out);
      collect(err);
    },
    outboundService: async (req) => {
      const url = new URL(req.url);
      if (url.pathname === `/applications/${client}/token`) {
        const user = users.get((await req.json()).access_token);
        return user === undefined ? new Response(null, { status: 404 }) : Response.json({ user });
      }
      return Response.json({ full_name: "NeoTech/Camcraft", ...repo });
    },
  });
  t.after(() => mf.dispose());
  /** Read the login policy, or set it to `on` or `off`. */
  const login = async (state) => {
    const answer = await mf.dispatchFetch(`${channel}/login/config`, {
      method: state === undefined ? "GET" : "PUT",
      headers: { Authorization: `Bearer ${secret}`, "Content-Type": "application/json" },
      ...(state === undefined ? {} : { body: JSON.stringify({ login: state }) }),
    });
    assert.equal(answer.status, 200);
    return (await answer.json()).login;
  };
  await login("on");
  const account = (name, id) => {
    const token = `gho_${random()}`;
    users.set(token, { login: name, id });
    return token;
  };
  const exchange = async (github, body = {}, previous) => {
    const answer = await mf.dispatchFetch(`${channel}/login`, {
      method: "POST",
      headers: {
        Authorization: `Bearer ${github}`,
        "Content-Type": "application/json",
        ...(previous === undefined ? {} : { "X-Coor-Refresh": previous }),
      },
      body: JSON.stringify(body),
    });
    return { status: answer.status, body: await answer.json() };
  };
  const access = async (bearer, body) => {
    const answer = await mf.dispatchFetch(`${channel}/login/access`, {
      method: body === undefined ? "GET" : "POST",
      headers: {
        Authorization: `Bearer ${bearer}`,
        ...(body === undefined ? {} : { "Content-Type": "application/json" }),
      },
      ...(body === undefined ? {} : { body: typeof body === "string" ? body : JSON.stringify(body) }),
    });
    return { status: answer.status, body: await answer.json() };
  };
  return { mf, secret, repo, account, exchange, access, login, log: () => lines.join("") };
}

export const approve = (login, extra = {}) => ({
  action: "approve",
  login,
  role: "worker",
  agents: 1,
  days: 90,
  ...extra,
});
