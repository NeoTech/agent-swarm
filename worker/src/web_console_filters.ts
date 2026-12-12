// Collapsible web console filters, the active filter chips and the role help popover of issues #262 and #438, from WHATWG HTML details, DOM and Web Storage APIs.
import consoleHelp from "./console_help_data.js";
import roleHelp from "./role_help_data.js";
import { DOING_VALUES } from "./web_console_doing.js";
import { FLEET_ROLES } from "./web_console_roles.js";

/** The role help panel: the lines of console_help.json, as the old "Role help" box showed them. */
export const roleHelpPanel = `<section id="role-help-panel" class="card" role="dialog" aria-label="Role help" hidden>${consoleHelp
  .map((line) => `<p>${line}</p>`)
  .join("")}<button id="role-help-close">Close</button></section>`;

const attribute = (value: string): string => value.replaceAll("&", "&amp;").replaceAll('"', "&quot;");
const roleTips: Record<string, string> = roleHelp;
const roleOptions = FLEET_ROLES.map((role) => {
  const tip = roleTips[role];
  return `<option value="${role}"${tip ? ` title="${attribute(tip)}"` : ""}>${role}</option>`;
}).join("");
const doingOptions = ["all", ...DOING_VALUES].map((value) => `<option value="${value}">${value}</option>`).join("");

/** The filter line: the folded filter area, a chip for each active filter and the time of the last update. */
export const filterBar = (writable: boolean): string => `<div class="filter-bar">
<details id="filter-disclosure" class="filter-disclosure"><summary id="filter-toggle">Filters</summary>
<div class="filters" aria-label="Page filters">
<label>Search <span class="clear-field"><input id="search" type="search" placeholder="Search the whole page"><button id="clear-search" aria-label="Clear search">×</button></span></label>
<label>Agent <span class="clear-field"><input id="agent-filter" type="search" placeholder="Filter fleet agents"><button id="clear-agent" aria-label="Clear agent">×</button></span></label>
<span class="filter-choice"><label>Role <select id="role-filter">${roleOptions}</select></label><button id="role-help" class="help-button" aria-label="Role help" aria-controls="role-help-panel" aria-expanded="false" title="Role help">?</button></span>
<label>Doing <select id="doing-filter">${doingOptions}</select></label>
${writable ? '<label>Owner <select id="owner-filter"><option value="">All owners</option></select></label>' : ""}
<button class="chip" id="outdated" aria-pressed="false">Outdated</button>
<button class="chip" id="retired" aria-pressed="false" title="Show agents whose tokens are all revoked or expired">Retired</button>
<button class="chip" id="gone" aria-pressed="false" title="Show agents with no live stream; the broker keeps them 14 days">Gone</button>
<label><input type="checkbox" id="services"> Show services</label>
<button class="chip" id="clear-filters">Clear filters</button>
</div></details>
<div id="filter-chips" role="group" aria-label="Active filters"></div>
<time id="updated"></time>
</div>`;

export const webConsoleFilters = String.raw`
// Issues #262 and #438: the filter area is folded to one line until the user opens it. The browser remembers that choice, as it remembers the theme.
function setFilterDisclosure() {
  let saved = '';
  try { saved = localStorage.getItem('coor.console.filters'); } catch { /* The default is closed. */ }
  el('filter-disclosure').open = saved === 'open';
}
// The click on the summary comes before the browser toggles the details, so the new state is the opposite of the current one.
el('filter-toggle').onclick = () => {
  try { localStorage.setItem('coor.console.filters', el('filter-disclosure').open ? 'closed' : 'open'); } catch { /* The filters still fold. */ }
};
/** Each filter that is not at its default, with the action that removes it. */
function activeFilters() {
  const list = [], add = (label, clear) => list.push({label, clear});
  const search = el('search').value.trim(), agentQuery = el('agent-filter').value.trim();
  if (role !== 'all') add('role: ' + role, () => { role = 'all'; });
  if (doing !== 'all') add('doing: ' + doing, () => { doing = 'all'; });
  if (selectedOwner !== '') add('owner: ' + (selectedOwner === null ? 'No owner' : selectedOwner), () => { selectedOwner = ''; });
  if (search) add('search: ' + search, () => { el('search').value = ''; });
  if (agentQuery) add('agent: ' + agentQuery, () => { el('agent-filter').value = ''; });
  if (outdated) add('outdated only', () => { outdated = false; });
  if (retired) add('retired shown', () => { retired = false; });
  if (gone) add('gone shown', () => { gone = false; });
  if (el('services').checked) add('services shown', () => { el('services').checked = false; });
  return list;
}
function renderFilterChips() {
  const list = activeFilters(), box = el('filter-chips');
  if (!sectionChanged('filter-chips', list.map(item => item.label))) return;
  box.replaceChildren();
  list.forEach((item, index) => {
    const chip = text('button', item.label + ' ×'); chip.className = 'chip filter-chip';
    chip.setAttribute('aria-label', 'Remove the filter ' + item.label);
    // The chip goes away: the focus moves to the chip that takes its place, else to the Filters line.
    chip.onclick = () => { item.clear(); update(); (box.children[index] || box.children[index - 1] || el('filter-toggle')).focus(); };
    box.append(chip);
  });
}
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
`;

export const webConsoleFiltersStyle = String.raw`
.filter-bar{display:flex;flex-wrap:wrap;align-items:center;gap:0 12px}
.filter-disclosure{flex:none}.filter-disclosure[open]{flex:1 1 100%}
.filter-disclosure>summary{display:list-item;align-content:center;min-height:44px}
.filter-choice{display:inline-flex;align-items:center;gap:6px}
#filter-chips{display:flex;flex-wrap:wrap;gap:6px;min-width:0}
.filter-chip{font-size:13px;max-width:20rem;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
#updated{margin-left:auto;font-size:13px;color:var(--mut)}
.help-button{padding:0 8px;border-radius:22px;font-weight:700}
#role-help-panel{position:fixed;top:64px;left:50%;transform:translateX(-50%);z-index:20;width:min(32rem,calc(100vw - 32px));max-height:calc(100vh - 96px);overflow-y:auto;margin:0;box-shadow:0 2px 12px #0003}
#role-help-panel p{margin:4px 0}
@media(min-width:701px){
 body{padding:0 16px 16px}
 .help-button{min-width:44px;min-height:44px}
 #status,#role-tip{margin:0}
 .filters{padding:4px 0;gap:6px 14px}
 .console-section>summary{margin:2px 0}
 table{border-spacing:0 3px}
 th{padding:2px 8px}
}
`;
