// Collapsible web console filters and the role help popover of issue #262, from WHATWG HTML details, DOM and Web Storage APIs.
import consoleHelp from "./console_help_data.js";

/** The role help panel: the lines of console_help.json, as the old "Role help" box showed them. */
export const roleHelpPanel = `<section id="role-help-panel" class="card" role="dialog" aria-label="Role help" hidden>${consoleHelp
  .map((line) => `<p>${line}</p>`)
  .join("")}<button id="role-help-close">Close</button></section>`;

/** The "?" button next to the "Fleet role" label. */
export const roleHelpButton =
  '<button id="role-help" class="help-button" aria-label="Role help" aria-controls="role-help-panel" aria-expanded="false" title="Role help">?</button>';

export const webConsoleFilters = String.raw`
// Issue #262: the filter area folds to one line. The browser remembers the open or closed choice of the user, as it remembers the theme.
const phoneLayout = matchMedia('(max-width: 700px)');
function savedFilterState() {
  try { const value = localStorage.getItem('coor.console.filters'); return value === 'open' || value === 'closed' ? value : ''; } catch { return ''; }
}
function setFilterDisclosure() {
  const saved = savedFilterState();
  el('filter-disclosure').open = saved ? saved === 'open' : !phoneLayout.matches;
}
// The click on the summary comes before the browser toggles the details, so the new state is the opposite of the current one.
el('filter-toggle').onclick = () => {
  try { localStorage.setItem('coor.console.filters', el('filter-disclosure').open ? 'closed' : 'open'); } catch { /* The filters still fold. */ }
};
function filterSummaryText() {
  const parts = ['role: ' + role];
  if (doing !== 'all') parts.push('doing: ' + doing);
  if (fullDetails) parts.push('owner: ' + (selectedOwner === null ? 'No owner' : selectedOwner || 'all'));
  const search = el('search').value.trim(), agentQuery = el('agent-filter').value.trim();
  if (search) parts.push('search: ' + search);
  if (agentQuery) parts.push('agent: ' + agentQuery);
  if (outdated) parts.push('outdated only');
  if (retired) parts.push('retired shown');
  if (gone) parts.push('gone shown');
  parts.push('services ' + (el('services').checked ? 'shown' : 'hidden'));
  return parts.join(' · ');
}
function renderFilterSummary() { el('filter-summary').textContent = filterSummaryText(); }
function showRoleHelp(open) {
  el('role-help-panel').hidden = !open;
  el('role-help').setAttribute('aria-expanded', String(open));
  if (open) el('role-help-close').focus(); else el('role-help').focus();
}
el('role-help').onclick = event => { event?.stopPropagation?.(); showRoleHelp(el('role-help-panel').hidden); };
el('role-help-close').onclick = () => showRoleHelp(false);
el('role-help-panel').hidden = true;
el('role-help-panel').onkeydown = event => { if (event.key === 'Escape') { event.preventDefault(); showRoleHelp(false); } };
setFilterDisclosure();
phoneLayout.addEventListener('change', setFilterDisclosure);
renderFilterSummary();
`;

export const webConsoleFiltersStyle = String.raw`
.filter-disclosure>summary{display:list-item;overflow:hidden;white-space:nowrap;text-overflow:ellipsis}
.filter-disclosure[open] #filter-summary{display:none}
#filter-summary{margin-left:8px;font-size:13px}
.filter-disclosure:not([open])>.filters{display:none}
.help-button{padding:0 8px;border-radius:22px;font-weight:700}
#role-help-panel{position:fixed;top:64px;left:50%;transform:translateX(-50%);z-index:20;width:min(32rem,calc(100vw - 32px));max-height:calc(100vh - 96px);overflow-y:auto;margin:0;box-shadow:0 2px 12px #0003}
#role-help-panel p{margin:4px 0}
@media(min-width:701px){
 body{padding:8px 16px}
 h1{font-size:20px;margin:0 0 4px}
 .filter-disclosure>summary{padding:4px 0;min-height:44px}
 .help-button{min-width:44px;min-height:44px}
 .console-header{gap:6px 12px}
 #status,#role-tip{margin:0}
 .console-nav{padding:4px 10px}
 .filters{padding:4px 0;gap:6px 10px}
 .console-section>summary{margin:6px 0}
 table{border-spacing:0 3px}
 th{padding:2px 8px}
}
`;
