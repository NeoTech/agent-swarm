// The one text form of a `file:` lease key and the comparison of two paths (docs/protocol.md, section 7); Unicode normalization forms (UAX #15), the property Default_Ignorable_Code_Point (UAX #44) and ECMAScript String.prototype.normalize.

import { parseSlotKey } from "./build_rules.js";

const PREFIX = "file:";
/** A character that a reader does not see: a format character, a filler, a variation selector, or a line or paragraph separator. */
const HIDDEN = /[\p{Cf}\p{Default_Ignorable_Code_Point}\p{Zl}\p{Zp}]/u;
const ALL_HIDDEN = new RegExp(HIDDEN.source, "gu");
/** A pull request key in any spelling. The lease of the agent that drives PR N is `file:pr/<N>`, with no leading zero. */
const PR_FORM = /^pr\/0*([0-9]+)$/;

/**
 * The form in which two paths are compared: NFC, small letters, no hidden character, one kind of space and no space
 * at the end of a part. Paths with one form are one file for a reader, or on a file system that ignores case.
 */
export function pathForm(path: string): string {
  // The usual path: a heartbeat compares many of them.
  if (/^[!-~]*$/.test(path)) return path.toLowerCase();
  return path
    .normalize("NFC")
    .toLowerCase()
    .normalize("NFC")
    .replace(ALL_HIDDEN, "")
    .split("/")
    .map((part) => part.trim().replace(/\s/g, " "))
    .join("/");
}

/** The form in which two lease keys are compared. Only a `file:` key has more than one spelling. */
export function keyForm(key: string): string {
  if (!key.startsWith(PREFIX)) return key;
  return PREFIX + pathForm(key.slice(PREFIX.length)).replace(PR_FORM, "pr/$1");
}

/**
 * Why a take cannot make a new lease with this key, or null. `key` has passed `keyFamily`. A renewal and a release
 * have no such check: a broker of an older version can have stored a key that this refuses.
 */
export function newKeyProblem(key: string): string | null {
  if (!key.startsWith(PREFIX)) return null;
  const path = key.slice(PREFIX.length);
  const form = keyForm(key);
  if (parseSlotKey(form) !== null)
    return `${form} is a build slot: ask for one with POST .../build (coor queue build take)`;
  if (HIDDEN.test(path)) return "the path of a file key has a character that is not visible: remove it";
  if (path.split("/").some((part) => part.trim() !== part))
    return "a part of the path of a file key starts or ends with a space: remove it";
  if (path.normalize("NFC") !== path)
    return `the path of a file key must have the Unicode form NFC: use the key ${key.normalize("NFC")}`;
  if (PR_FORM.test(pathForm(path)) && !/^pr\/[1-9][0-9]{0,9}$/.test(path))
    return 'the key of a pull request is "file:pr/<N>": small letters and a number with no leading zero';
  return null;
}
