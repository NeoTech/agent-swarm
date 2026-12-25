// The text rule of the message log (docs/protocol.md, sections 7, 8 and 11): the error for a text that the log does not store, and the writer of a message that the broker makes itself, which never stops the work around it.
import type { AppendInput, MessageLog } from "./log.js";
import { type Envelope, errorResponse } from "./protocol.js";
import { holdsToken } from "./token_rules.js";

/** The log does not store this message: one of its texts has the form of a token. The error does not repeat the text. */
export class UnstorableText extends Error {
  constructor() {
    super("log storage: a message holds a text of the token form");
    this.name = "UnstorableText";
  }
}

/** The answer for a failed channel request: 400 for a text that the log does not store, else 500 with one diagnostic line. */
export function failedRequest(error: unknown): Response {
  if (error instanceof UnstorableText)
    return errorResponse(
      400,
      "bad_request",
      "the request makes a message with a text of the token form: use a different name, key, branch or reason",
    );
  console.error("coor: channel request failed:", error instanceof Error ? error.name : "unknown error");
  return errorResponse(500, "internal", "the broker could not complete the request");
}

/** Refuse a name before it is stored if a message that the broker makes from it later cannot be stored. */
export function checkStorable(...texts: string[]): void {
  if (holdsToken(...texts)) throw new UnstorableText();
}

/**
 * Store the first of `forms` that the log takes: the full message, then forms with fewer names. A message about a
 * record is never a reason to stop the work on the other records, so this does not throw for a text. With no form
 * left it writes one diagnostic line and returns null. Each other error of the storage goes to the caller.
 */
export function appendFirst(log: MessageLog, forms: readonly AppendInput[], now: number): Envelope | null {
  for (const form of forms) {
    try {
      return log.append(form, now).message;
    } catch (error) {
      if (!(error instanceof UnstorableText)) throw error;
    }
  }
  console.error(
    `coor: the log does not store the text of a ${forms[0]?.kind ?? "broker"} message: no message was sent`,
  );
  return null;
}
