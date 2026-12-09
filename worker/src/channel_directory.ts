// Broker channel directory using Cloudflare Durable Object SQLite storage; channel syntax follows GitHub REST API docs.
import { parseChannel, parseChannelName } from "./channel.js";
import { OBJECT_ORIGIN } from "./forward.js";
import type { Env } from "./index.js";
import { errorResponse } from "./protocol.js";
import { webCredential } from "./web_console.js";

function directory(env: Env): DurableObjectStub {
  return env.CHANNEL.get(env.CHANNEL.idFromName("\u0000coor-channel-directory"));
}

/** True when `key` (lower case `owner/repo`) is a channel that this broker has seen. */
export async function isKnownChannel(env: Env, key: string): Promise<boolean> {
  const answer = await directory(env).fetch(`${OBJECT_ORIGIN}/directory`);
  if (!answer.ok) return false;
  const body = await answer.json<{ channels?: unknown }>();
  return Array.isArray(body.channels) && body.channels.includes(key);
}

/** Only web logins can read the broker-wide names. Agent credentials stay channel-scoped. */
export async function webChannels(request: Request, env: Env): Promise<Response> {
  const caller = await webCredential(request, env);
  if (caller instanceof Response) return caller;
  if (request.method !== "GET") return errorResponse(405, "method_not_allowed", "channel list needs GET");
  if (new URL(request.url).search !== "") return errorResponse(400, "bad_request", "channel list takes no query");
  return directory(env).fetch(`${OBJECT_ORIGIN}/directory`);
}

/** Index only successful authenticated traffic, including policy updates, token issue and sends. */
export async function rememberChannel(request: Request, response: Response, env: Env): Promise<void> {
  if (!(response.ok || response.status === 101) || !request.headers.has("Authorization")) return;
  const parts = new URL(request.url).pathname.split("/");
  if (parts[1] !== "v1" || parts[2] !== "channels") return;
  // GET login is public. Its success proves no credential.
  if (parts[5] === "login" && parts.length === 6 && request.method === "GET") return;
  const channel = parseChannel(parts[3] ?? "", parts[4] ?? "");
  if (!channel.ok) return;
  const answer = await directory(env).fetch(`${OBJECT_ORIGIN}/directory`, { method: "POST", body: channel.key });
  if (!answer.ok) throw new Error("channel directory write failed");
}

/** Internal routes only. The public router cannot forward a request to these paths. */
export async function serveDirectory(request: Request, sql: SqlStorage): Promise<Response | null> {
  if (new URL(request.url).pathname !== "/directory") return null;
  sql.exec("CREATE TABLE IF NOT EXISTS known_channels (name TEXT PRIMARY KEY)");
  if (request.method === "GET") {
    const channels = sql.exec<{ name: string }>("SELECT name FROM known_channels ORDER BY name").toArray();
    return Response.json({ channels: channels.map((row) => row.name) }, { headers: { "Cache-Control": "no-store" } });
  }
  if (request.method !== "POST") return errorResponse(405, "method_not_allowed", "directory needs GET or POST");
  const channel = parseChannelName(await request.text());
  if (!channel.ok) return errorResponse(400, "bad_channel", "invalid directory channel");
  sql.exec("INSERT OR IGNORE INTO known_channels (name) VALUES (?)", channel.key);
  return new Response(null, { status: 204 });
}
