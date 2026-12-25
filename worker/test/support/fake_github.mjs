// Test support for runner enrolment (NeoTech/agent-swarm#304): a fake GitHub on 127.0.0.1 with one public repository of a person, and a start of the coor binary. The token and each runner config are random and open nothing.
import { randomBytes } from "node:crypto";
import { createServer } from "node:http";
import { spawnTied } from "../../scripts/tied.mjs";

const custom = (names) => names.map((name) => ({ id: 1, name, type: "custom" }));
const WORKFLOW = "on: workflow_dispatch\njobs:\n  a:\n    runs-on: pr-test\n";

/**
 * Start the server. `runners` is the list of GitHub, with one runner that coor
 * did not make; `made` has each JIT runner with its secret config.
 */
export async function startGitHub(channel) {
  const token = `github_pat_${randomBytes(20).toString("hex")}`;
  const base = `/repos/${channel}`.toLowerCase();
  const system = [
    { id: 0, name: "self-hosted", type: "read-only" },
    { id: 0, name: "linux", type: "read-only" },
  ];
  const runners = [
    { id: 1, name: "machine-01", os: "linux", status: "online", busy: false, labels: [...system, ...custom(["pr-test"])] },
  ];
  const made = [];

  function answer(method, path, body) {
    if (path === base) return { full_name: channel, private: false, owner: { type: "User" } };
    if (path === `${base}/actions/permissions/fork-pr-contributor-approval`)
      return { approval_policy: "all_external_contributors" };
    if (path === `${base}/contents/.github/workflows`) return [{ name: "ci.yml", type: "file" }];
    if (path === `${base}/contents/.github/workflows/ci.yml`) return WORKFLOW;
    const list = `${base}/actions/runners`;
    if (path === list) return { total_count: runners.length, runners };
    if (path === `${list}/generate-jitconfig` && method === "POST") {
      const runner = { id: 100 + made.length, name: body.name, os: "linux", status: "online", busy: false };
      const config = randomBytes(900).toString("base64");
      made.push({ name: body.name, labels: body.labels, config });
      runners.push({ ...runner, labels: custom(body.labels) });
      return { runner, encoded_jit_config: config };
    }
    const [, id, labels] = /^\/(\d+)(\/labels)?$/.exec(path.slice(list.length)) ?? [];
    const index = runners.findIndex((runner) => runner.id === Number(id));
    if (index < 0) return null;
    if (method === "DELETE" && !labels) return runners.splice(index, 1) && undefined;
    const runner = runners[index];
    if (method === "POST") runner.labels.push(...custom(body.labels));
    if (method === "PUT") runner.labels = [...system, ...custom(body.labels)];
    return { total_count: runner.labels.length, labels: runner.labels };
  }

  const server = createServer(async (request, response) => {
    let text = "";
    for await (const chunk of request) text += chunk;
    if (request.headers.authorization !== `Bearer ${token}`) return response.writeHead(401).end("{}");
    const path = new URL(request.url, "http://localhost").pathname.toLowerCase();
    const body = answer(request.method, path, text === "" ? null : JSON.parse(text));
    if (body === null) return response.writeHead(404).end("{}");
    if (body === undefined) return response.writeHead(204).end();
    response.writeHead(request.method === "POST" ? 201 : 200, { "Content-Type": "application/json" });
    response.end(typeof body === "string" ? body : JSON.stringify(body));
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const close = () =>
    new Promise((resolve) => {
      server.close(resolve);
      server.closeAllConnections();
    });
  return { url: `http://127.0.0.1:${server.address().port}`, token, runners, made, close };
}

/** Start the binary. `done` resolves at its exit; each output also goes to `outputs`. */
export function runCli(bin, args, env, outputs) {
  const child = spawnTied(bin, args, { env, stdio: ["ignore", "pipe", "pipe"] });
  const text = { stdout: "", stderr: "" };
  for (const name of ["stdout", "stderr"])
    child[name].on("data", (chunk) => {
      text[name] += chunk;
      outputs.push(String(chunk));
    });
  const done = new Promise((resolve, reject) => {
    const timer = setTimeout(() => child.kill("SIGKILL"), 180_000);
    child.on("error", reject);
    child.on("close", (code) => {
      clearTimeout(timer);
      resolve({ code, ...text });
    });
  });
  return { child, done };
}
