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
 * that no log content goes into the test report.
 */
export async function waitForLog(read, expected, what) {
  const has = (text) => (typeof expected === "string" ? text.includes(expected) : expected.test(text));
  const found = await waitFor(() => {
    const text = read();
    return has(text) ? { text } : null;
  }, `the log line: ${what}`);
  return found.text;
}
