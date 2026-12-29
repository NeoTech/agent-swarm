// The web console asks less often while its tab is hidden (NeoTech/agent-swarm#691); Page Visibility of the WHATWG HTML standard (`document.visibilityState`, `visibilitychange`).

/** Page script. It goes before each part that makes a request. */
export const webConsoleVisible = String.raw`
// The work to do at once when the tab is shown again.
const shownWork = [];
// A hidden tab asks about once in this time, so the bell, the title count and the notifications still come.
const HIDDEN_MS = 60000;
function pageHidden() { return document.visibilityState === 'hidden'; }
// Do the work each ms milliseconds while the tab is shown, and at once when it is shown again.
// While the tab is hidden, do it each hiddenMs milliseconds, or not at all without hiddenMs.
function everyShown(work, ms, hiddenMs = Infinity) {
  let last = Date.now();
  const run = () => { last = Date.now(); work(); };
  // A browser can run the timers of a hidden tab only once a minute, and a little early: half a step is the
  // tolerance. After a clock change the distance counts, so a clock that goes back does not stop the work.
  setInterval(() => { if (!pageHidden() || Math.abs(Date.now() - last) >= hiddenMs - ms / 2) run(); }, ms);
  shownWork.push(run);
}
document.addEventListener('visibilitychange', () => { if (!pageHidden()) for (const work of shownWork) work(); });
`;
