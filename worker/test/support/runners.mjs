// Test support for runner enrolment (NeoTech/agent-swarm#304): calls of the runners route, fake keys and a fake sealed secret. Each value is made in the test run; no value opens anything.
import { createHash, randomBytes } from "node:crypto";
import { BASE, auth } from "./broker.mjs";

export const CREATOR = "runner-maker:admin";
export const HOST = "host-one:worker";
export const ADMIN = "boss:admin";

export const hex = (bytes) => randomBytes(bytes).toString("hex");
export const printOf = (key) => createHash("sha256").update(Buffer.from(key, "hex")).digest("hex");

/** One operation. `who` is `<agent>:<role>` of the local test identity; `token` is a real token or the admin secret. */
export async function call(mf, who, op, { base = BASE, token } = {}) {
  const res = await mf.dispatchFetch(`${base}/runners`, {
    method: "POST",
    headers: {
      ...(token === undefined ? auth(who) : { Authorization: `Bearer ${token}` }),
      "Content-Type": "application/json",
    },
    body: typeof op === "string" ? op : JSON.stringify(op),
  });
  return { status: res.status, headers: res.headers, body: await res.json() };
}

/** `[status, error code]` of an answer. */
export const result = (answer) => [answer.status, answer.body.error?.code ?? null];

export const config = (mf, set, options) => call(mf, ADMIN, { op: "config", set }, options);

/** Publish a new key for the host and approve it. Returns the key. */
export async function approvedHost(mf, who = HOST, labels = ["pr-test"], extra = {}, options = {}) {
  const key = hex(32);
  const enrolled = await call(mf, who, { op: "enrol", public_key: key }, options);
  if (enrolled.status !== 201) throw new Error(`enrol: ${JSON.stringify(enrolled.body)}`);
  const host = who.split(":")[0];
  const approved = await call(mf, ADMIN, { op: "approve", host, fingerprint: printOf(key), labels, ...extra }, options);
  if (approved.status !== 200) throw new Error(`approve: ${JSON.stringify(approved.body)}`);
  return key;
}

/** Set the creating agent and the labels of the channel. */
export async function turnOn(mf, set = {}, options = {}) {
  const answer = await config(mf, { creator: "runner-maker", labels: ["pr-test", "cut"], ...set }, options);
  if (answer.status !== 200) throw new Error(`config: ${JSON.stringify(answer.body)}`);
}

export const sealed = () => ({
  sender_key: hex(32),
  ephemeral_key: hex(32),
  wrap_nonce: hex(12),
  wrapped_key: hex(48),
  nonce: hex(12),
  ciphertext: hex(3000),
});

/** Request and store one runner. Returns the request answer and the sealed secret. */
export async function stored(mf, who = HOST, labels = ["pr-test"], options = {}, creator = CREATOR) {
  const asked = await call(mf, who, { op: "request", labels }, options);
  if (asked.status !== 201) throw new Error(`request: ${JSON.stringify(asked.body)}`);
  const secret = sealed();
  const put = await call(mf, creator, { op: "put", id: asked.body.id, runner_id: 77, secret }, options);
  if (put.status !== 201) throw new Error(`put: ${JSON.stringify(put.body)}`);
  return { ...asked.body, secret };
}
