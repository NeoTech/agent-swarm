// Broker channel directory using Cloudflare Durable Object SQLite storage; channel syntax follows GitHub REST API docs.
import { parseChannel, parseChannelName } from "./channel.js";
import { OBJECT_ORIGIN } from "./forward.js";
import type { Env } from "./index.js";
import { errorResponse } from "./protocol.js";
import { webCredential } from "./web_console.js";

function directory(env: Env): DurableObjectStub {
  return env.CHANNEL.get(env.CHANNEL.idFromName("\u0000coor-channel-directory"));
}

/** How long a name of an older broker stays in the list when no agent uses the channel. */
export const UNUSED_KEEP_MS = 30 * 24 * 60 * 60 * 1000;

/** True when `key` (lower case `owner/repo`) is a channel that a token of this broker has used. */
export async function isAgentChannel(env: Env, key: string): Promise<boolean> {
  const answer = await directory(env).fetch(`${OBJECT_ORIGIN}/directory`);
  if (!answer.ok) return false;
  const body = await answer.json<{ agent_channels?: unknown }>();
  return Array.isArray(body.agent_channels) && body.agent_channels.includes(key);
}

/** Only web logins can read the broker-wide names. Agent credentials stay channel-scoped. */
export async function webChannels(request: Request, env: Env): Promise<Response> {
  const caller = await webCredential(request, env);
  if (caller instanceof Response) return caller;
  if (request.method !== "GET") return errorResponse(405, "method_not_allowed", "channel list needs GET");
  if (new URL(request.url).search !== "") return errorResponse(400, "bad_request", "channel list takes no query");
  const answer = await directory(env).fetch(`${OBJECT_ORIGIN}/directory`);
  if (!answer.ok) return answer;
  const { channels } = await answer.json<{ channels: unknown }>();
  return Response.json({ channels }, { headers: { "Cache-Control": "no-store" } });
}

/** Index only successful traffic with a coor token or the admin secret, including policy updates, token issue and sends. A web login only looks at a channel. */
export async function rememberChannel(request: Request, response: Response, env: Env): Promise<void> {
  if (!(response.ok || response.status === 101) || !/^Bearer /i.test(request.headers.get("Authorization") ?? ""))
    return;
  const parts = new URL(request.url).pathname.split("/");
  if (parts[1] !== "v1" || parts[2] !== "channels") return;
  // The sign-in has no coor token yet: the first request with the new token indexes the channel.
  if (parts[5] === "login" && parts.length === 6) return;
  const channel = parseChannel(parts[3] ?? "", parts[4] ?? "");
  if (!channel.ok) return;
  const answer = await directory(env).fetch(`${OBJECT_ORIGIN}/directory`, { method: "POST", body: channel.key });
  if (!answer.ok) throw new Error("channel directory write failed");
}

/**
 * Make the table, or add the columns that a table of an older broker does not have. `agent` is 1 for a channel that a
 * token used. An older broker did not store this, so each of its names starts with 0: the next request of an agent
 * sets it, and a name with no such request leaves the list at `until_ms`.
 */
function createDirectory(sql: SqlStorage, now: number): void {
  sql.exec("CREATE TABLE IF NOT EXISTS known_channels (name TEXT PRIMARY KEY)");
  const columns = new Set(
    sql
      .exec("PRAGMA table_info(known_channels)")
      .toArray()
      .map((row) => row["name"]),
  );
  if (!columns.has("agent")) sql.exec("ALTER TABLE known_channels ADD COLUMN agent INTEGER NOT NULL DEFAULT 0");
  if (!columns.has("until_ms")) sql.exec("ALTER TABLE known_channels ADD COLUMN until_ms INTEGER");
  sql.exec("UPDATE known_channels SET until_ms = ? WHERE agent = 0 AND until_ms IS NULL", now + UNUSED_KEEP_MS);
  sql.exec("DELETE FROM known_channels WHERE agent = 0 AND until_ms <= ?", now);
}

/** Internal routes only. The public router cannot forward a request to these paths. */
export async function serveDirectory(request: Request, sql: SqlStorage, now = Date.now()): Promise<Response | null> {
  if (new URL(request.url).pathname !== "/directory") return null;
  createDirectory(sql, now);
  if (request.method === "GET") {
    const rows = sql.exec<{ name: string; agent: number }>("SELECT name, agent FROM known_channels ORDER BY name");
    const names = rows.toArray();
    return Response.json(
      {
        channels: names.map((row) => row.name),
        agent_channels: names.filter((row) => row.agent === 1).map((row) => row.name),
      },
      { headers: { "Cache-Control": "no-store" } },
    );
  }
  if (request.method !== "POST") return errorResponse(405, "method_not_allowed", "directory needs GET or POST");
  const channel = parseChannelName(await request.text());
  if (!channel.ok) return errorResponse(400, "bad_channel", "invalid directory channel");
  // No write for a name that is there already: this runs for each request.
  sql.exec(
    "INSERT INTO known_channels (name, agent) VALUES (?, 1) ON CONFLICT(name) DO UPDATE SET agent = 1, until_ms = NULL WHERE agent = 0",
    channel.key,
  );
  return new Response(null, { status: 204 });
}
