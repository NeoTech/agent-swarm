// Test support: wait for a condition with a deadline in place of a fixed sleep or a counted retry loop (issue #219). Node.js timers only.

/**
 * Call `check` until it gives a truthy value, and return that value. A slow
 * runner only makes the wait longer: the result does not depend on how fast
 * the machine is. Fails after `timeoutMs`, so a lost event cannot hang a test.
 * The last call of `check` is at or after the deadline. `what` is a text, or
 * a function that gives the text at the timeout.
 */
export async function waitFor(check, what, { timeoutMs = 15_000, everyMs = 20 } = {}) {
  const deadline = Date.now() + timeoutMs;
  for (;;) {
    const started = Date.now();
    const value = await check();
    if (value) return value;
    if (started >= deadline)
      throw new Error(`timeout after ${timeoutMs} ms: ${typeof what === "function" ? what() : what}`);
    await new Promise((resolve) => setTimeout(resolve, everyMs));
  }
}

/**
 * Wait until the collected Worker output holds `expected` (a RegExp or a
 * text), and return that output. workerd writes a log line asynchronously:
 * the line can arrive after the answer of its request (issue #223). `read`
 * gives the output collected so far. The timeout text names only `what`, so
 * that no log content goes into the test report. `options` go to `waitFor`.
 */
export async function waitForLog(read, expected, what, options) {
  // The end of the first match, or -1. A match counts only when its line is
  // complete (a newline follows it, or the match itself ends with one): a
  // line that arrives in chunks must not reach a negative check with its
  // trailing fields missing.
  const matchEnd = (text) => {
    if (typeof expected === "string") {
      const at = text.indexOf(expected);
      return at < 0 ? -1 : at + expected.length;
    }
    const flags = expected.flags.replace(/[gy]/g, "");
    const found = new RegExp(expected.source, flags).exec(text);
    return found ? found.index + found[0].length : -1;
  };
  const found = await waitFor(
    () => {
      const text = read();
      const end = matchEnd(text);
      const complete = end >= 0 && (text[end - 1] === "\n" || text.indexOf("\n", end) >= 0);
      return complete ? { text } : null;
    },
    `the log line: ${what}`,
    options,
  );
  return found.text;
}
