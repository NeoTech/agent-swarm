// Test support: a console session broker part with a fake GitHub that expires access tokens after 8 hours and rotates the refresh token (GitHub OAuth refresh token docs). No network.

import assert from "node:assert/strict";
import { AuditLog } from "../../dist/audit.js";
import { mintToken } from "../../dist/auth.js";
import { grantText, parseGrant, seal, sealKey, unseal } from "../../dist/console_seal.js";
import { ConsoleSessions } from "../../dist/console_sessions.js";
import { Gate } from "../../dist/gate.js";
import { TokenTable } from "../../dist/token_table.js";
import { defaultLimits } from "../../dist/token_rules.js";
import { storage } from "./sqlite.mjs";

export const T0 = Date.UTC(2026, 11, 8);
export const MINUTE = 60_000;
export const HOUR = 60 * MINUTE;
const CHANNEL = "neotech/camcraft";

/** `github.mode` is the answer of the renewal: ok, refused, config or unavailable. `github.now` is its clock. */
export function renewalSetup() {
  const store = storage();
  const tokens = new TokenTable(store);
  const audit = new AuditLog(store);
  let serial = 0;
  const mint = () => {
    serial++;
    return { access: `ghu_TEST_access_${serial}`, refresh: `ghr_TEST_refresh_${serial}` };
  };
  const github = { pair: mint(), expires: T0 + 8 * HOUR, now: T0, mode: "ok", renewals: 0, during: undefined };
  const verify = async (token) => {
    if (token !== github.pair.access || github.now >= github.expires)
      return { ok: false, refusal: { status: 401, code: "github_token", message: "x" } };
    return { ok: true, value: { id: 123, login: "ExampleUser", permission: "admin", expiresAt: github.expires } };
  };
  const renew = async (refresh) => {
    github.renewals++;
    github.during?.();
    if (github.mode !== "ok") return { kind: github.mode };
    if (refresh !== github.pair.refresh) return { kind: "refused" };
    github.pair = mint();
    github.expires = github.now + 8 * HOUR;
    return { kind: "ok", ...github.pair };
  };
  const sessions = new ConsoleSessions(store, tokens, audit, verify, renew);
  const gate = new Gate(tokens, audit, undefined, sessions);
  return { store, tokens, audit, sessions, gate, github };
}

/** A console session as login_desk.ts makes it. `refresh: false` makes the bare seal from before #381. */
export async function login(part, { refresh = true } = {}) {
  const minted = await mintToken();
  const issued = part.tokens.issue(
    minted.id,
    minted.hash,
    { agent: "gh-123.console", role: "console", limits: defaultLimits("console"), ttl_days: 30 },
    "github:ExampleUser",
    T0,
  );
  assert.equal(issued.ok, true);
  part.store.sql.exec("INSERT INTO console_sessions VALUES (?, ?, ?)", minted.id, 123, "ExampleUser");
  const key = await sealKey(minted.token);
  const { access, refresh: stored } = part.github.pair;
  part.sessions.start(
    minted.id,
    CHANNEL,
    await seal(grantText(access, refresh ? stored : null), key, minted.id),
    T0,
    false,
  );
  const header = JSON.stringify({ kind: "token", id: minted.id, hash: minted.hash, seal: key });
  return {
    ...minted,
    header,
    credential: JSON.parse(header),
    /** The pair in the stored seal. */
    async stored() {
      const [row] = part.store.sql
        .exec("SELECT sealed FROM console_session_state WHERE token_id = ?", minted.id)
        .toArray();
      const grant = parseGrant(await unseal(row.sealed, key, minted.id));
      return { access: grant.access, refresh: grant.refresh };
    },
  };
}

/** One console request at `now`: the recheck, then the admission, as channel_object.ts does it. */
export async function request(part, session, now) {
  await part.sessions.recheck(session.credential, now);
  return part.gate.admit(session.header, "console", now);
}

/** No GitHub token text in an audit entry, a suspension or a refusal. */
export function assertNoSecret(part, session) {
  const now = part.github.now;
  const text = JSON.stringify([
    part.audit.entries({}, now),
    part.sessions.held(session.id) ?? null,
    part.gate.admit(session.header, "console", now),
    part.store.sql.exec("SELECT * FROM console_session_state").toArray(),
  ]);
  assert.doesNotMatch(text, /gh[our]_/);
}
