// The process version of a channel (NeoTech/agent-swarm#517): a monotonic version that a privileged caller sets, one broker event for each new version, and the version that each agent says it read; docs/protocol.md section 32, Cloudflare Durable Objects SQLite storage.
import type { AuditLog } from "./audit.js";
import { isCoordinator } from "./coordinator_lease.js";
import type { LogStorage, MessageLog } from "./log.js";
import { BROKER_AGENT, type Envelope, errorResponse } from "./protocol.js";
import { type Caller, holdsToken } from "./token_rules.js";

/** The broker event of a new process version. */
export const PROCESS_EVENT = "process_version";
/** The largest version number: a safe integer in each client. */
export const MAX_PROCESS_VERSION = 2_147_483_647;
export const MAX_PROCESS_FILES = 64;
export const MAX_PROCESS_PATH = 200;
export const MAX_PROCESS_SUMMARY = 500;
/** The newest versions whose file lists the broker keeps. An agent whose read is older reloads every document. */
export const MAX_PROCESS_CHANGES = 64;
/** The most files that the answer names as missed. Above it, the agent reloads every document. */
export const MAX_MISSED_FILES = 256;

/** The SQL part of the storage. */
type Sql = LogStorage["sql"];

export interface ProcessInput {
  version: number;
  commit: string | null;
  files: string[];
  summary: string;
}

/** The 400 message of a bad set body (docs/protocol.md, section 32). */
export const PROCESS_RULE = `a process version needs exactly version (an integer 1 to ${MAX_PROCESS_VERSION}), commit (7 to 64 hex characters, or null), files (at most ${MAX_PROCESS_FILES} relative paths of at most ${MAX_PROCESS_PATH} characters of A-Z a-z 0-9 . _ - /) and summary (at most ${MAX_PROCESS_SUMMARY} printable characters, one line)`;

/** The 400 message of a bad read body. */
export const READ_RULE = `a process read needs exactly version (an integer 1 to ${MAX_PROCESS_VERSION})`;

// No empty, `.` or `..` part: the CLI refuses the same paths (cli/src/process_view.rs).
const PATH_RE = /^(?!.*(?:^|\/)\.{0,2}(?:\/|$))[A-Za-z0-9._\-/]+$/;
const COMMIT_RE = /^[0-9a-f]{7,64}$/;
// One printable line: no control character, no separator, no format or direction character, no lone surrogate.
const SUMMARY_BAD =
  // eslint-disable-next-line no-control-regex -- the rule is about control characters
  /[\u0000-\u001f\u007f-\u009f\u00ad\u061c\u180e\u200b-\u200f\u2028-\u202e\u2060-\u206f\ufeff\ufff9-\ufffb]|[\ud800-\udbff](?![\udc00-\udfff])|(?<![\ud800-\udbff])[\udc00-\udfff]/;

function isVersion(value: unknown): value is number {
  return typeof value === "number" && Number.isInteger(value) && value >= 1 && value <= MAX_PROCESS_VERSION;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

export function processInput(value: unknown): value is ProcessInput {
  if (!isRecord(value) || Object.keys(value).length !== 4) return false;
  const { version, commit, files, summary } = value;
  return (
    isVersion(version) &&
    (commit === null || (typeof commit === "string" && COMMIT_RE.test(commit))) &&
    Array.isArray(files) &&
    files.length <= MAX_PROCESS_FILES &&
    files.every((f) => typeof f === "string" && f.length <= MAX_PROCESS_PATH && PATH_RE.test(f)) &&
    new Set(files).size === files.length &&
    typeof summary === "string" &&
    summary.length <= MAX_PROCESS_SUMMARY &&
    !SUMMARY_BAD.test(summary) &&
    !holdsToken(summary, ...(files as string[]))
  );
}

export function readInput(value: unknown): value is { version: number } {
  return isRecord(value) && Object.keys(value).length === 1 && isVersion(value["version"]);
}

/** True for a caller that can set the process version: an admin, a channel-admin, a coordinator token or the holder of `coordinator:main`. */
export function canSet(storage: LogStorage, caller: Caller, now: number): boolean {
  return (
    caller.role === "admin" ||
    caller.role === "channel-admin" ||
    caller.role === "coordinator" ||
    isCoordinator(storage, caller, now)
  );
}

export interface ProcessView {
  version: number | null;
  commit: string | null;
  files: string[];
  summary: string;
  set_at: string | null;
}

/** The changes that one agent did not read. */
export interface MissedChanges {
  /** Each file of each version above the read of the agent, the newest change first. */
  missed_files: string[];
  /** True when `missed_files` cannot be complete: the agent reloads every process document. */
  missed_all: boolean;
}

const NONE: ProcessView = { version: null, commit: null, files: [], summary: "", set_at: null };

/** The paths of a stored file list. */
function storedFiles(text: unknown): string[] {
  let files: unknown;
  try {
    files = JSON.parse(String(text));
  } catch {
    files = [];
  }
  return Array.isArray(files) ? files.filter((f): f is string => typeof f === "string") : [];
}

function json(body: unknown, status = 200): Response {
  return Response.json(body, { status, headers: { "Cache-Control": "no-store" } });
}

export class ProcessDesk {
  constructor(private readonly storage: LogStorage) {
    const sql: Sql = storage.sql;
    sql.exec(
      "CREATE TABLE IF NOT EXISTS process_version (id INTEGER PRIMARY KEY, version INTEGER NOT NULL, commit_sha TEXT, files TEXT NOT NULL, summary TEXT NOT NULL, set_ms INTEGER NOT NULL)",
    );
    sql.exec(
      "CREATE TABLE IF NOT EXISTS process_reads (agent TEXT PRIMARY KEY, version INTEGER NOT NULL, read_ms INTEGER NOT NULL)",
    );
    // The file list of each kept version: an agent that missed more than one version gets the files of them all.
    sql.exec("CREATE TABLE IF NOT EXISTS process_changes (version INTEGER PRIMARY KEY, files TEXT NOT NULL)");
  }

  /** The current process version of the channel, or the empty view. */
  current(): ProcessView {
    const row = this.storage.sql
      .exec("SELECT version, commit_sha, files, summary, set_ms FROM process_version WHERE id = 1")
      .toArray()[0];
    if (row === undefined) return NONE;
    return {
      version: Number(row["version"]),
      commit: typeof row["commit_sha"] === "string" ? row["commit_sha"] : null,
      files: storedFiles(row["files"]),
      summary: String(row["summary"]),
      set_at: new Date(Number(row["set_ms"])).toISOString(),
    };
  }

  /** Drop the read of an agent that is gone from the console and has no live token, as the client versions. */
  purge(now: number): void {
    this.storage.sql.exec(
      "DELETE FROM process_reads WHERE agent NOT IN (SELECT agent FROM console_agents) AND agent NOT IN (SELECT agent FROM tokens WHERE expires_ms > ? AND revoked_ms IS NULL)",
      now,
    );
  }

  /** The version that the agent said it read, or null. */
  readOf(agent: string): number | null {
    const row = this.storage.sql.exec("SELECT version FROM process_reads WHERE agent = ?", agent).toArray()[0];
    return row === undefined ? null : Number(row["version"]);
  }

  /** The presence and console fields of one agent: the version it read, and true when it is behind a set version. */
  fields(
    agent: string,
    version = this.current().version,
  ): { process_read: number | null; process_behind: boolean; process_version: number | null } {
    const read = this.readOf(agent);
    return {
      process_read: read,
      process_behind: version !== null && (read === null || read < version),
      process_version: version,
    };
  }

  /**
   * The files of each version above the read of the agent. The list is complete only when the broker still has
   * a version at or below that read: then no later version was dropped. An agent with no read missed everything.
   */
  missed(agent: string): MissedChanges {
    const { process_read: read, process_behind: behind } = this.fields(agent);
    if (!behind) return { missed_files: [], missed_all: false };
    const rows = this.storage.sql.exec("SELECT version, files FROM process_changes ORDER BY version DESC").toArray();
    const later = rows.filter((row) => read === null || Number(row["version"]) > read);
    const files = [...new Set(later.flatMap((row) => storedFiles(row["files"])))];
    return {
      missed_files: files.slice(0, MAX_MISSED_FILES),
      missed_all: read === null || later.length === rows.length || files.length > MAX_MISSED_FILES,
    };
  }

  /** The answer of each process route: the channel version, the read of the caller and what the caller missed. */
  private view(caller: Caller) {
    const view = this.current();
    return { ...view, ...this.fields(caller.agent, view.version), ...this.missed(caller.agent) };
  }

  /** `GET /process`: the channel version and the read of the caller. */
  show(caller: Caller): Response {
    return json(this.view(caller));
  }

  /**
   * `PUT /process`: store a higher version and append one event to `all`, in one
   * transaction. An equal version with the same content changes nothing; a lower
   * version, or an equal version with other content, is a 409.
   */
  set(
    value: unknown,
    caller: Caller,
    now: number,
    audit: AuditLog,
    log: MessageLog,
    channel: string,
  ): { response: Response; messages: Envelope[]; auditLine?: string } {
    if (!canSet(this.storage, caller, now))
      return {
        response: errorResponse(
          403,
          "forbidden",
          "only an admin, a channel-admin or the coordinator sets the process version",
        ),
        messages: [],
      };
    if (!processInput(value)) return { response: errorResponse(400, "bad_request", PROCESS_RULE), messages: [] };
    return this.storage.transactionSync(() => {
      const old = this.current();
      if (old.version !== null && value.version <= old.version) {
        const same =
          value.version === old.version &&
          value.commit === old.commit &&
          value.summary === old.summary &&
          JSON.stringify(value.files) === JSON.stringify(old.files);
        if (same)
          return {
            response: json({ ...this.view(caller), changed: false }),
            messages: [],
          };
        return {
          response: errorResponse(
            409,
            "process_version",
            `the channel has process version ${old.version}; a new version must be higher`,
          ),
          messages: [],
        };
      }
      this.storage.sql.exec(
        "INSERT INTO process_version VALUES (1, ?, ?, ?, ?, ?) ON CONFLICT(id) DO UPDATE SET version = excluded.version, commit_sha = excluded.commit_sha, files = excluded.files, summary = excluded.summary, set_ms = excluded.set_ms",
        value.version,
        value.commit,
        JSON.stringify(value.files),
        value.summary,
        now,
      );
      this.storage.sql.exec("INSERT INTO process_changes VALUES (?, ?)", value.version, JSON.stringify(value.files));
      this.storage.sql.exec(
        "DELETE FROM process_changes WHERE version NOT IN (SELECT version FROM process_changes ORDER BY version DESC LIMIT ?)",
        MAX_PROCESS_CHANGES,
      );
      const auditLine = audit.record(caller.actor, "process_set", "process version", `version ${value.version}`, now);
      const message = log.append(
        {
          channel,
          from: BROKER_AGENT,
          to: "all",
          kind: "event",
          event: PROCESS_EVENT,
          body: JSON.stringify({
            version: value.version,
            commit: value.commit,
            files: value.files,
            summary: value.summary,
          }),
          nonce: null,
        },
        now,
      ).message;
      return {
        response: json({ ...this.view(caller), changed: true }),
        messages: [message],
        auditLine,
      };
    });
  }

  /** `POST /process/read`: the caller read this version. A version above the channel version is a 409. */
  read(value: unknown, caller: Caller, now: number): Response {
    if (!readInput(value)) return errorResponse(400, "bad_request", READ_RULE);
    if (caller.agent === "") return errorResponse(400, "bad_request", "the caller is not an agent");
    const version = this.current().version;
    if (version === null || value.version > version)
      return errorResponse(
        409,
        "process_version",
        version === null
          ? "the channel has no process version"
          : `the channel has process version ${version}; a read cannot be higher`,
      );
    this.storage.sql.exec(
      "INSERT INTO process_reads VALUES (?, ?, ?) ON CONFLICT(agent) DO UPDATE SET version = excluded.version, read_ms = excluded.read_ms",
      caller.agent,
      value.version,
      now,
    );
    return this.show(caller);
  }
}

/** The channel object routes of the process version, or null for each other path. */
export function serveProcess(
  path: string,
  method: string,
  command: unknown,
  caller: Caller,
  now: number,
  host: { process: ProcessDesk; audit: AuditLog; log: MessageLog },
): { response: Response; messages: Envelope[]; auditLine?: string } | null {
  const { process: desk, audit, log } = host;
  if (path === "/process" && method === "GET") return { response: desk.show(caller), messages: [] };
  if (path === "/process/read" && method === "POST") return { response: desk.read(command, caller, now), messages: [] };
  if (path !== "/process/set" || method !== "POST") return null;
  if (!isRecord(command) || typeof command["channel"] !== "string")
    return { response: errorResponse(400, "bad_request", PROCESS_RULE), messages: [] };
  return desk.set(command["value"], caller, now, audit, log, command["channel"]);
}
