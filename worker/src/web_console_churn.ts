// Churning leases in the web console (issue #264): the "churn" badge and the Churning box from the `churn` list of the console snapshot, and the Clear button of a person with write access (issue #332); WHATWG DOM and Fetch APIs.

/** The Churning box above the Fleet table. It is hidden when no lease churns. */
export const churnBox = `<section id="churn-box" class="card" aria-label="Churning leases" hidden><h2>Churning</h2><div id="churn-list"></div></section>`;

/** Definitions only: the page puts this script before the view script, so the first render has them. */
export const webConsoleChurn = String.raw`
let churn = [];
// Issue #332: the keys that this page cleared, with the last release that the clear hides. A snapshot that was
// already on its way when the person cleared still has the item; it stays hidden until a newer release.
const clearedHere = new Map();
// The broker sends the list; an older broker sends none. Each item is checked before use.
const validChurn = item => item && typeof item.key === 'string' && Number.isSafeInteger(item.cycles) && Number.isFinite(item.last_ms) && Array.isArray(item.agents);
const shownChurn = item => validChurn(item) && !(clearedHere.get(item.key) >= item.last_ms);
const churnOf = key => churn.find(item => shownChurn(item) && item.key === key) || null;
function churnBadge(key) {
  const item = churnOf(key);
  if (!item) return null;
  const badge = text('span', 'churn'); badge.className = 'churn-badge';
  badge.title = item.cycles + ' short holds in a row' + (item.last_reason ? '. Last reason: ' + item.last_reason : '');
  return badge;
}
function renderChurn() {
  const list = churn.filter(shownChurn);
  el('churn-box').hidden = list.length === 0;
  if (!sectionChanged('churn', [repository, list, list.map(item => timeLabel(item.last_ms)), list.map(item => item.agents.map(display))])) return;
  el('churn-list').replaceChildren();
  for (const item of list) {
    const line = document.createElement('div'); line.className = 'churn-line'; line.dataset.key = item.key;
    line.append(leaseLink(item.key), text('span', ' · ' + item.cycles + ' cycles · ' + item.agents.map(display).join(', ') + ' · last '), time(item.last_ms));
    if (typeof item.last_reason === 'string') line.append(text('span', ' · last reason: ' + item.last_reason));
    const reasons = (Array.isArray(item.reasons) ? item.reasons : []).filter(entry => entry && typeof entry.reason === 'string' && Number.isSafeInteger(entry.count));
    if (fullDetails) line.append(' ', churnClearButton(item.key, item.last_ms));
    if (reasons.length) { const node = text('p', 'Reasons: ' + reasons.map(entry => entry.reason + ' (' + entry.count + ')').join('; ')); node.className = 'muted'; line.append(node); }
    el('churn-list').append(line);
  }
}
// Issue #332: a person clears one item after they act on it. The broker keeps the clear; a new short cycle shows the key again.
function churnClearButton(key, lastMs) {
  const button = text('button', 'Clear'); button.className = 'churn-clear';
  button.title = 'Hide ' + key + ' until a new short cycle';
  button.onclick = async () => {
    button.disabled = true;
    try {
      const answer = await call('/churn/clear', {method: 'POST', headers: {'Content-Type': 'application/json'}, body: JSON.stringify({key})});
      clearedHere.set(key, lastMs);
      keepScroll(render);
      setStatus(answer && answer.cleared === true ? 'Cleared ' + key + ' from the Churning box.' : key + ' is not in the Churning box now. Nothing changed.');
    } catch (error) { button.disabled = false; setStatus('Clear failed: ' + error.message); }
  };
  return button;
}
`;

export const webConsoleChurnStyle = String.raw`
#churn-box{border-color:var(--lease-red)}
#churn-box h2{font-size:15px;margin:0 0 4px;color:var(--lease-red)}
.churn-line p{margin:2px 0 6px}
.churn-clear{font-size:12px;padding:1px 8px}
.churn-badge{display:inline-block;white-space:nowrap;font-size:11px;font-weight:700;color:var(--lease-red);border:1px solid currentColor;border-radius:10px;padding:1px 6px}
`;
