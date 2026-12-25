// The limits of the GitHub checks of a login, for one caller (docs/protocol.md, section 13); GitHub REST API docs (check a token).

import { CallerWindow } from "./caller_window.js";

const MINUTE_MS = 60_000;
/** The most GitHub tokens whose account one isolate remembers. */
const MAX_TOKENS = 4096;

/** What GitHub said: it accepted the login, it refused the login, or it gave no answer. */
export type LoginResult = "accepted" | "refused" | "unanswered";

/** One login whose GitHub check can start. */
export interface LoginCheck {
  /** GitHub named the account of the token. */
  account(id: number): void;
  /** The check ended. A check that never ends stays counted as refused. */
  end(result: LoginResult): void;
}

/**
 * Each check counts before the call to GitHub starts. A login counts for its
 * GitHub account when the broker knows the account: from a live coor token
 * that the login refreshes, or from an earlier check of the same GitHub token.
 * Each other login counts for its address. The counts are for one isolate.
 */
export class LoginLimits {
  /** The logins of one address. Many agents can have one address, so it is far above a fleet. */
  private readonly visits = new CallerWindow(240, MINUTE_MS);
  /** The logins of one address that GitHub refused, and the logins in progress. */
  private readonly refused = new CallerWindow(20, 10 * MINUTE_MS);
  /** The logins of one address to which GitHub gave no answer. */
  private readonly unanswered = new CallerWindow(20, MINUTE_MS);
  /** The checks of one account, with each result. */
  private readonly checks = new CallerWindow(20, MINUTE_MS);
  /** The account of each GitHub token that a check named. The key is the hash of the token. */
  private readonly accounts = new Map<string, number>();

  /** Count one login of an address. Gives the seconds to wait, or 0. */
  visit(address: string, now: number): number {
    const wait = this.visits.wait(address, now);
    if (wait === 0) this.visits.count(address, now);
    return wait;
  }

  /** Count one GitHub check, or give the seconds to wait. `account` is the account of a live coor token. */
  start(address: string, tokenHash: string, account: number | undefined, now: number): LoginCheck | number {
    const known = account ?? this.accounts.get(tokenHash);
    if (known !== undefined) {
      const wait = this.checks.wait(String(known), now);
      if (wait > 0) return wait;
      this.checks.count(String(known), now);
      return { account: (id) => this.remember(tokenHash, id), end: () => undefined };
    }
    const wait = Math.max(this.refused.wait(address, now), this.unanswered.wait(address, now));
    if (wait > 0) return wait;
    this.refused.count(address, now);
    return {
      account: (id) => {
        this.remember(tokenHash, id);
        this.checks.count(String(id), now);
      },
      end: (result) => {
        if (result === "refused") return;
        this.refused.giveBack(address, now);
        if (result === "unanswered") this.unanswered.count(address, now);
      },
    };
  }

  private remember(tokenHash: string, account: number): void {
    this.accounts.delete(tokenHash);
    const oldest = this.accounts.size >= MAX_TOKENS ? this.accounts.keys().next().value : undefined;
    if (oldest !== undefined) this.accounts.delete(oldest);
    this.accounts.set(tokenHash, account);
  }
}
