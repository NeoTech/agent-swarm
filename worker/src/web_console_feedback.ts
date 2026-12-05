// Console disclosure, navigation and JSON presentation from WHATWG DOM and Web Storage APIs.
export const webConsoleFeedback = String.raw`
const sections = ['fleet', 'leases', 'messages', ...(fullDetails ? ['send', 'admin'] : [])];
function resetSections() {
  for (const id of sections) el('section-' + id).open = id !== 'messages' && id !== 'admin';
}
function setupSections() {
  resetSections();
  try {
    const saved = JSON.parse(localStorage.getItem('coor.console.sections') || '{}');
    for (const id of sections) if (typeof saved?.[id] === 'boolean') el('section-' + id).open = saved[id];
  } catch { /* Invalid or disabled storage leaves the defaults. */ }
  for (const id of sections) {
    el('section-' + id).ontoggle = () => {
      const saved = Object.fromEntries(sections.map(name => [name, el('section-' + name).open]));
      try { localStorage.setItem('coor.console.sections', JSON.stringify(saved)); } catch { /* The section still works. */ }
    };
    el('jump-' + id).onclick = event => { event.preventDefault(); jump(id); };
  }
}
function jump(id) {
  if (!sections.includes(id)) return;
  const section = el('section-' + id); section.open = true; section.ontoggle();
  section.scrollIntoView({behavior: 'smooth', block: 'start'});
  // Issue #296: the Send link goes to the form and puts the focus on the message field; preventScroll keeps the smooth scroll.
  if (id === 'send' && !el('body').disabled) el('body').focus({preventScroll: true});
}
function updateNavCounts(fleet, leases) {
  el('jump-fleet').textContent = 'Fleet (' + fleet + ')';
  el('jump-leases').textContent = 'Leases (' + leases + ')';
}
function jsonDetails(value) {
  const pre = document.createElement('pre'), source = JSON.stringify(value, null, 2);
  const tokens = /"(?:[^"\\]|\\.)*"(?:\s*:)?|\b(?:true|false|null)\b|-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?/g;
  let offset = 0;
  for (const match of source.matchAll(tokens)) {
    pre.append(text('span', source.slice(offset, match.index)));
    const token = match[0], span = text('span', token);
    span.className = 'json-' + (token.startsWith('"') ? token.endsWith(':') ? 'key' : 'string' : token === 'null' ? 'null' : ['true', 'false'].includes(token) ? 'boolean' : 'number');
    pre.append(span); offset = match.index + token.length;
  }
  pre.append(text('span', source.slice(offset))); return pre;
}
function roleTip(node, role) {
  if (!ROLE_HELP[role]) return;
  node.title = ROLE_HELP[role]; node.tabIndex = 0;
  node.onclick = event => { event.stopPropagation(); const tip = el('role-tip'); tip.textContent = tip.textContent === ROLE_HELP[role] ? '' : ROLE_HELP[role]; };
  node.onkeydown = event => { if (['Enter', ' '].includes(event.key)) { event.preventDefault(); node.onclick(event); } };
}
function setupRoleTips() {
  // The chips of the shared role list (web_console_roles.ts): each chip has its filter click from the view script.
  for (const role of roles.filter(role => ROLE_HELP[role])) {
    const chip = el('role-' + role), choose = chip.onclick;
    roleTip(chip, role);
    const tip = chip.onclick;
    chip.onclick = event => { tip(event || {stopPropagation(){}}); choose(); };
  }
}
let updatedAt = null;
function updateClock() {
  const node = el('updated');
  node.textContent = updatedAt === null ? '' : 'updated ' + Math.max(0, Math.floor((Date.now() - updatedAt) / 1000)) + ' s ago';
  node.title = updatedAt === null ? '' : new Date(updatedAt).toLocaleString();
}
let firstHealth = null, healthBusy = false;
async function refreshHealth() {
  if (healthBusy) return;
  healthBusy = true;
  try {
    const response = await fetch('/health', {credentials: 'same-origin', cache: 'no-store'});
    if (!response.ok) throw new Error('HTTP ' + response.status);
    const health = await response.json();
    if (typeof health.version !== 'string' || typeof health.commit !== 'string') throw new Error('invalid health response');
    const identity = JSON.stringify([health.version, health.commit, health.deployed_at]);
    if (firstHealth === null) firstHealth = identity;
    keepScroll(() => { el('new-version').hidden = identity === firstHealth; });
    const footer = el('broker-version'); footer.replaceChildren(text('span', 'broker ' + health.version + ' · '));
    const commit = text('a', health.commit);
    if (/^[a-f0-9]{7,40}$/i.test(health.commit)) {
      commit.href = 'https://github.com/NeoTech/agent-swarm/commit/' + health.commit;
      commit.target = '_blank'; commit.rel = 'noopener noreferrer';
    }
    const deployed = new Date(health.deployed_at);
    footer.append(commit, text('span', ' · deployed ' + (health.deployed_at && Number.isFinite(deployed.getTime()) ? deployed.toLocaleString() : 'unknown')));
    el('health-status').textContent = '';
  } catch (error) { el('health-status').textContent = 'Version update failed: ' + error.message + ', retrying'; }
  finally { healthBusy = false; }
}
function setupNavigation() {
  let prefix = 0;
  document.addEventListener('keydown', event => {
    if (event.ctrlKey || event.metaKey || event.altKey || event.target?.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(event.target?.tagName)) return;
    // Issue #158: Escape closes the profile panel, also from its Close button; typing in a field keeps Escape.
    if (event.key === 'Escape') { prefix = 0; closeProfileByKey(event); return; }
    if (event.target?.tagName === 'BUTTON') return;
    if (event.key === '/') { event.preventDefault(); el('filter-disclosure').open = true; el('search').focus(); prefix = 0; return; }
    if (event.key === 'g') { prefix = Date.now(); return; }
    const id = {f:'fleet', l:'leases', m:'messages', s:'send'}[event.key];
    if (prefix && Date.now() - prefix < 1500 && id) { event.preventDefault(); jump(id); }
    prefix = 0;
  });
  window.addEventListener('scroll', () => { el('top').hidden = window.scrollY < window.innerHeight; });
  el('top').onclick = () => window.scrollTo({top: 0, behavior: 'smooth'});
}
el('role-tip').onclick = () => { el('role-tip').textContent = ''; };
setupSections(); setupNavigation(); setupRoleTips();
void refreshHealth();
setInterval(() => { void refreshHealth(); }, 30000);
setInterval(updateClock, 1000);
`;

export const webConsoleFeedbackStyle = String.raw`
.console-nav{position:sticky;top:0;z-index:10;display:flex;gap:16px;white-space:nowrap;overflow-x:auto;background:var(--card);padding:10px;border-bottom:1px solid var(--line)}
.console-section{scroll-margin-top:4rem}.console-section>summary{list-style:none;font-size:18px;font-weight:600;margin:12px 0}.console-section>summary::-webkit-details-marker{display:none}
.console-section>summary::before{content:'▶ ';font-size:14px}.console-section[open]>summary::before{content:'▼ '}
.console-section>summary h2{display:inline;margin:0}
#messages>details>summary{display:list-item;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;list-style-position:inside}
#messages>details[open]>summary{white-space:normal}#messages .message-body{white-space:normal}
.clear-field{display:inline-flex;position:relative}.clear-field input{padding-right:48px}.clear-field button{position:absolute;min-width:44px;right:2px;top:2px;bottom:2px;border:0;padding:0 6px}
.clear-field input::-webkit-search-cancel-button{display:none}
#role-tip:not(:empty){position:fixed;bottom:16px;left:16px;z-index:20;max-width:min(28rem,calc(100vw - 32px));padding:12px;background:var(--card);border:1px solid var(--line);border-radius:8px;box-shadow:0 2px 12px #0003}
#agent-card{position:fixed;top:16px;right:16px;z-index:15;width:min(28rem,calc(100vw - 32px));max-height:calc(100vh - 96px);overflow-y:auto;overscroll-behavior:contain;margin:0;box-shadow:0 2px 12px #0003}
#updated{margin-left:auto;color:var(--mut)}#status,#health-status{color:var(--lease-amber)}#top{position:fixed;bottom:16px;right:16px}
:root{--json-key:#754400;--json-string:#126032;--json-number:#134eaa;--json-boolean:#8126a0;--json-null:#a52935}
:root[data-theme="dark"]{--json-key:#ffd580;--json-string:#92e6a7;--json-number:#8ab9ff;--json-boolean:#e6a3ff;--json-null:#ffacb4}
@media(prefers-color-scheme:dark){:root[data-theme="auto"]{--json-key:#ffd580;--json-string:#92e6a7;--json-number:#8ab9ff;--json-boolean:#e6a3ff;--json-null:#ffacb4}}
/* Issue #199: on a phone each agent is one compact card; the leases are its main content. */
@media(max-width:700px){
 #fleet tr.fleet-row{display:grid;grid-template-columns:minmax(0,1fr) repeat(3,auto);gap:0 8px;align-items:baseline;padding:6px 8px;margin:6px 0}
 #fleet tr.fleet-row>td{padding:1px 0;min-width:0}
 #fleet tr.fleet-row>td::before{content:none}
 #fleet td.col-agent{font-size:15px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
 #fleet td.col-owner,#fleet td.col-role{color:var(--mut);font-size:12px}
 #fleet td.col-leases,#fleet td.col-version{grid-column:1/-1;white-space:normal}
 #fleet td.col-leases:empty,#fleet td.col-version:empty{display:none}
}
/* Issue #199: dashboard mode (?dashboard=1) hides the filters and the help. */
:root[data-dashboard] body{max-width:none}
:root[data-dashboard] :is(#filter-disclosure,[id$="-help"],[id$="-help-panel"],#owner-filters,.mobile-sort,#jump-send,#jump-admin,#section-send,#section-admin){display:none!important}
.json-key{color:var(--json-key)}.json-string{color:var(--json-string)}.json-number{color:var(--json-number)}.json-boolean{color:var(--json-boolean)}.json-null{color:var(--json-null)}
`;
