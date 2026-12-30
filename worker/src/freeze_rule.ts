// Who can send and end a FREEZE (NeoTech/agent-swarm#523); docs/protocol.md, section 4. The word rule is the rule of cli/src/agent/holds.rs, Unicode White_Space per the Unicode character database.

import type { SendInput } from "./validate.js";

/**
 * The FREEZE word of a send request: the first word of a text message, or the
 * name of a typed command. Null for each other request.
 */
export function freezeWord(input: Pick<SendInput, "kind" | "body" | "command">): "FREEZE" | "UNFREEZE" | null {
  let word: string;
  if (input.kind === "command") {
    const cmd = input.command?.cmd;
    if (cmd !== "freeze" && cmd !== "unfreeze") return null;
    word = cmd.toUpperCase();
  } else if (input.kind === undefined) {
    word = input.body.split(/\p{White_Space}+/u).find((part) => part !== "") ?? "";
    let end = word.length;
    while (end > 0 && ":.,!;".includes(word.charAt(end - 1))) end--;
    word = word.slice(0, end);
  } else return null;
  return word === "FREEZE" || word === "UNFREEZE" ? word : null;
}

/** The answer to a sender that cannot send or end a FREEZE. */
export function freezeRefusal(word: "FREEZE" | "UNFREEZE"): string {
  const next =
    word === "FREEZE"
      ? "Ask the coordinator. To stop work for at most 4 hours, send HOLD all."
      : "Ask the coordinator.";
  return `the ${word} had no effect: only a coordinator or an admin can send or end a FREEZE. ${next}`;
}
