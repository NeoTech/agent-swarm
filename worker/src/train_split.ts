// The split of a merge train on its candidate results (NeoTech/agent-swarm#349, docs/decisions/349-merge-train.md section 7): bisect and prefixes over prefixes of the members that are left; pure function of the stored train.
import type { Candidate, Train } from "./train_state.js";

/**
 * What the results of the current train base decide:
 * - `wait`: an open candidate can still change the answer (prefixes only);
 * - `green`: land the first `landing` members (the full set, or a tested prefix: a partial landing);
 * - `failed`: the member at index `failed` fails; the first `failed` members are a tested prefix to land first;
 * - `split`: a red set and no green prefix: the merger builds a shorter prefix.
 * `red` is the shortest red candidate when the decision rests on it, and `green` the green prefix below it: the
 * merger confirms each one at GitHub first.
 */
export type Decision =
  | { kind: "wait" }
  | { kind: "green"; landing: number }
  | { kind: "failed"; failed: number; red: Candidate; green?: Candidate }
  | { kind: "split"; red: Candidate };

/**
 * Every candidate is a prefix of the members that are left, so its length names it. The base itself counts as
 * green (a train forms only on a base without a red hold, or for a `fix-hold` train of one). A PR fails only when
 * the candidate where it is the last new PR is red and the candidate before it is green: one flaky run cannot remove
 * a PR without a second run that names it (section 7). A red result trumps a longer green one (a flaky green).
 */
export function decide(t: Train): Decision {
  const current = t.candidates.filter((c) => c.base_head === t.base_head);
  const reds = current.filter((c) => c.result === "red").sort((a, b) => a.prs.length - b.prs.length);
  const red = reds[0];
  const limit = red?.prs.length ?? Infinity;
  const green = Math.max(
    0,
    ...current.filter((c) => c.result === "green" && c.prs.length < limit).map((c) => c.prs.length),
  );
  if (red === undefined && green === t.members.length && green > 0) return { kind: "green", landing: green };
  if (red !== undefined && red.prs.length === green + 1) {
    // The removal rests on the green prefix below the red too: the holder confirms both (a forged green below a red
    // would remove the next PR otherwise).
    const below = current.find((c) => c.result === "green" && c.prs.length === green);
    return { kind: "failed", failed: green, red, ...(below === undefined ? {} : { green: below }) };
  }
  // A shorter open candidate can still move the green prefix or the shortest red one.
  if (current.some((c) => c.open && c.prs.length < limit)) return { kind: "wait" };
  if (green > 0) return { kind: "green", landing: green };
  return red === undefined ? { kind: "wait" } : { kind: "split", red };
}
