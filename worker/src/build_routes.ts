// The HTTP boundary of the build slots (NeoTech/agent-swarm#389; docs/protocol.md, section 30); WHATWG Fetch standard. Moved out of index.ts for NeoTech/agent-swarm#304 with no change.
import { readJsonText } from "./body.js";
import { parseBuildBody } from "./build_rules.js";
import { command } from "./forward.js";
import { MAX_REQUEST_BYTES, errorResponse, refusalResponse } from "./protocol.js";
import type { Credential } from "./token_rules.js";

/** `POST` takes a slot or a place in the line, `DELETE` frees the slot and leaves the line, `GET` lists the hosts, their limits and the line. */
export async function buildRoute(
  request: Request,
  url: URL,
  stub: DurableObjectStub,
  channel: string,
  credential: Credential,
): Promise<Response> {
  const lineOnly = request.method === "DELETE" && url.search === "?scope=line"; // leaves the line, frees no slot
  if (url.search !== "" && !lineOnly) return errorResponse(400, "bad_request", "this route takes no query parameter");
  if (request.method === "GET") return command(stub, "/lease/build/list", credential, { channel });
  if (request.method === "DELETE")
    return command(stub, "/lease/build/release", credential, { channel, line_only: lineOnly });
  if (request.method !== "POST") return errorResponse(405, "method_not_allowed", "build needs GET, POST or DELETE");
  const text = await readJsonText(request, MAX_REQUEST_BYTES);
  if (!text.ok) return refusalResponse(text.refusal);
  const input = parseBuildBody(text.value);
  if (!input.ok) return refusalResponse(input.refusal);
  return command(stub, "/lease/build", credential, { channel, build: input.value });
}
