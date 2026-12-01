// Profile input validation per issue #119 and RFC 8259; metadata does not change token permissions.
import { githubLogin, record } from "./github_login.js";
import { holdsToken, isTokenAgent } from "./token_rules.js";
import { isWellFormed } from "./validate.js";

export interface ProfileInput {
  agent_id: string;
  name?: string;
  owner?: string;
  contact?: string;
  purpose?: string;
  groups?: string[];
}
export function profileInput(value: unknown): value is ProfileInput {
  const row = record(value);
  if (!isTokenAgent(row["agent_id"]) || Object.keys(row).length < 2) return false;
  for (const [key, field] of Object.entries(row)) {
    if (key === "agent_id") continue;
    if (key === "groups") {
      if (
        !Array.isArray(field) ||
        field.length > 16 ||
        new Set(field).size !== field.length ||
        !field.every((g: unknown) => typeof g === "string" && /^[a-z][a-z0-9-]{0,31}$/.test(g))
      )
        return false;
    } else if (key === "owner") {
      if (!githubLogin(field)) return false;
    } else if (["name", "contact", "purpose"].includes(key)) {
      if (
        typeof field !== "string" ||
        !isWellFormed(field) ||
        field.trim() !== field ||
        Array.from(field).some((char) => {
          const code = char.charCodeAt(0);
          return code < 32 || (code >= 127 && code <= 159);
        }) ||
        field.length > (key === "name" ? 80 : 256) ||
        (key === "name" && !field.length)
      )
        return false;
    } else return false;
  }
  return !holdsToken(...profileTexts(value as ProfileInput));
}
export function profileTexts(input: ProfileInput): string[] {
  return [
    input.agent_id,
    input.name ?? "",
    input.owner ?? "",
    input.contact ?? "",
    input.purpose ?? "",
    ...(input.groups ?? []),
  ];
}
