// Web console Audit view with WHATWG DOM and Fetch APIs; the channel audit history and its filters of docs/protocol.md (section 15), NeoTech/agent-swarm#155. Full-details sessions only.
import { AUDIT_OPERATIONS } from "./audit.js";

export const webConsoleAuditPanel = `
<details id="section-audit" class="console-section"><summary><h2 id="audit-heading">Audit</h2></summary>
<p class="muted">The audit lines of this channel from the last 30 days, the newest first. A line never shows a token.</p>
<div class="filters" aria-label="Audit filters">
<label>Since <input id="audit-since" placeholder="7d, 12h or 2026-12-01T10:00Z"></label>
<label>Agent <input id="audit-agent" placeholder="agent id"></label>
<label>Operation <select id="audit-op"><option value="">All</option>${AUDIT_OPERATIONS.map((op) => `<option value="${op}">${op}</option>`).join("")}</select></label>
<button id="audit-load">Show audit lines</button></div>
<p id="audit-status" role="status"></p>
<div class="table-wrap"><table><thead><tr><th>When</th><th>Operation</th><th>Who</th><th>Target</th><th>Why</th></tr></thead><tbody id="audit-rows"></tbody></table></div>
</details>`;

export const webConsoleAudit = String.raw`
let auditRequest = 0;
function clearAudit() {
  auditRequest++;
  el('audit-rows').replaceChildren();
  el('audit-heading').textContent = 'Audit';
  el('audit-status').textContent = '';
  el('audit-load').disabled = false;
}
async function loadAudit() {
  if (!base) { el('audit-status').textContent = 'Open a channel first.'; return; }
  const query = [['since', 'audit-since'], ['agent', 'audit-agent'], ['op', 'audit-op']]
    .map(([key, id]) => [key, String(el(id).value || '').trim()])
    .filter(([, value]) => value !== '')
    .map(([key, value]) => key + '=' + encodeURIComponent(value)).join('&');
  const request = ++auditRequest, channel = repository;
  el('audit-load').disabled = true; el('audit-status').textContent = 'Loading the audit lines of ' + channel + '.';
  try {
    const {entries} = await call('/audit' + (query ? '?' + query : ''));
    // A channel change during the request makes this answer old.
    if (request !== auditRequest) return;
    el('audit-rows').replaceChildren();
    for (const entry of entries) {
      const row = document.createElement('tr');
      for (const value of [entry.when, entry.what, entry.who, entry.target, entry.why]) row.append(text('td', String(value ?? '')));
      el('audit-rows').append(row);
    }
    el('audit-heading').textContent = 'Audit (' + entries.length + ')';
    el('audit-status').textContent = entries.length ? 'Audit lines of ' + channel + '.' : 'No audit line of ' + channel + ' matches the filters.';
  } catch (error) {
    if (request === auditRequest) el('audit-status').textContent = 'Audit failed: ' + error.message + '. Check the filters.';
  } finally {
    if (request === auditRequest) el('audit-load').disabled = false;
  }
}
el('audit-load').onclick = () => { void loadAudit(); };
`;
