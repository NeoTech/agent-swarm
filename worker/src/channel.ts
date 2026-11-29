// Channel name validation by the rule in docs/protocol.md ("Channel names"); GitHub owner/repo form from the GitHub REST API docs.

export const MAX_OWNER_LEN = 39;
export const MAX_REPO_LEN = 100;

const OWNER_RE = /^[A-Za-z0-9][A-Za-z0-9-]*$/;
const REPO_RE = /^[A-Za-z0-9._-]+$/;

export type ChannelResult =
  | { ok: true; display: string; key: string }
  | { ok: false; error: string };

/** Validate owner and repo parts. The rule is the same as in the CLI (cli/src/channel.rs). */
export function parseChannel(owner: string, repo: string): ChannelResult {
  if (owner.length === 0 || owner.length > MAX_OWNER_LEN || !OWNER_RE.test(owner)) {
    return { ok: false, error: "channel owner must be 1-39 characters of A-Z a-z 0-9 -" };
  }
  if (
    repo.length === 0 ||
    repo.length > MAX_REPO_LEN ||
    repo === "." ||
    repo === ".." ||
    !REPO_RE.test(repo)
  ) {
    return { ok: false, error: "channel repository must be 1-100 characters of A-Z a-z 0-9 . _ -" };
  }
  const display = `${owner}/${repo}`;
  return { ok: true, display, key: display.toLowerCase() };
}

/** Validate a full `owner/repo` name. There must be exactly one `/`. */
export function parseChannelName(name: string): ChannelResult {
  const parts = name.split("/");
  const owner = parts[0];
  const repo = parts[1];
  if (parts.length !== 2 || owner === undefined || repo === undefined) {
    return { ok: false, error: "channel must have the form owner/repo" };
  }
  return parseChannel(owner, repo);
}
