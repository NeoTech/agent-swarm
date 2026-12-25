// The one text form of a `file:` lease key and the comparison of two paths (docs/protocol.md, section 7); Unicode normalization forms (UAX #15), the property Default_Ignorable_Code_Point (UAX #44) and ECMAScript String.prototype.normalize.

import { parseSlotKey } from "./build_rules.js";

const PREFIX = "file:";
/** A character that a reader does not see: a format character, a filler, a variation selector, or a line or paragraph separator. */
const HIDDEN = /[\p{Cf}\p{Default_Ignorable_Code_Point}\p{Zl}\p{Zp}]/u;
const ALL_HIDDEN = new RegExp(HIDDEN.source, "gu");
/** A pull request key in any spelling. The lease of the agent that drives PR N is `file:pr/<N>`, with no leading zero. */
const PR_FORM = /^pr\/0*([0-9]+)$/;

/**
 * The full case fold of a text: two texts that differ only in letter case have one fold, also when a letter has more
 * than one capital form (sigma) or a capital form of two letters (sharp s). ECMAScript has no fold function: small,
 * capital, small joins the same letters as CaseFolding.txt (statuses C and F). Each code point goes alone, because
 * toLowerCase gives a sigma at the end of a word a different form. The dotless i stays a letter of its own.
 */
function caseFold(text: string): string {
  const fold = (c: string): string => (c === "\u0131" ? c : c.toLowerCase().toUpperCase());
  const small = (c: string): string => c.toLowerCase();
  return Array.from(Array.from(text, fold).join(""), small).join("");
}

/**
 * The form in which two paths are compared: a full case fold, NFC, no hidden character, one kind of space and no space
 * at the end of a part. Paths with one form are one file for a reader, or on a file system that ignores case.
 */
export function pathForm(path: string): string {
  // The usual path: a heartbeat compares many of them.
  if (/^[!-~]*$/.test(path)) return path.toLowerCase();
  // NFD first: a letter with a mark folds as the letter and the mark.
  return caseFold(path.replace(ALL_HIDDEN, "").normalize("NFD"))
    .normalize("NFC")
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
  if (HIDDEN.test(path))
    return "the path of a file key has a character that is not visible: remove it. If the name of the file has this character (for example a joiner or a variation selector), the file can have no key";
  if (path.split("/").some((part) => part.trim() !== part))
    return "a part of the path of a file key starts or ends with a space: remove it";
  if (path.normalize("NFC") !== path)
    return `the path of a file key must have the Unicode form NFC: use the key ${key.normalize("NFC")}`;
  if (PR_FORM.test(pathForm(path)) && !/^pr\/[1-9][0-9]{0,9}$/.test(path))
    return 'the key of a pull request is "file:pr/<N>": small letters and a number with no leading zero';
  return null;
}
