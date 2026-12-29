// The requests of the web console stop while its tab is hidden (NeoTech/agent-swarm#691); Page Visibility of the WHATWG HTML standard (`document.visibilityState`, `visibilitychange`).

/** Page script. It goes before each part that makes a request. */
export const webConsoleVisible = String.raw`
// The work to do at once when the tab is shown again.
const shownWork = [];
function pageHidden() { return document.visibilityState === 'hidden'; }
// Do the work now, or one time when a tab that opened in the background is shown.
function whenShown(work) {
  if (!pageHidden()) { work(); return; }
  const once = () => { shownWork.splice(shownWork.indexOf(once), 1); work(); };
  shownWork.push(once);
}
// Do the work each ms milliseconds while the tab is shown, and at once when it is shown again.
function everyShown(work, ms) {
  setInterval(() => { if (!pageHidden()) work(); }, ms);
  shownWork.push(work);
}
document.addEventListener('visibilitychange', () => { if (!pageHidden()) for (const work of [...shownWork]) work(); });
`;
