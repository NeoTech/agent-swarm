// Profile cards and CLI help using WHATWG DOM and Clipboard APIs; issue #119.
export const webConsoleProfiles = String.raw`
// Issue #273: selectedOwner null is the "No owner" choice; no owner name can be null. '' is all owners.
function ownerShown(agent) { return selectedOwner === null ? !agent.owner : !selectedOwner || agent.owner === selectedOwner; }
// The option value of an owner: the prefix keeps an owner with the name "none" apart from "No owner".
function ownerValue(owner) { return owner === null ? 'none' : owner ? 'owner:' + owner : ''; }
function renderOwners() {
  if (!fullDetails) return;
  // Issue #162: an owner whose agents are all retired has no choice while Retired is off; a selected owner keeps its choice.
  const shown = agents.filter(listed);
  const owners = new Set(shown.map(agent => agent.owner).filter(Boolean));
  if (selectedOwner) owners.add(selectedOwner);
  // Issue #273: "No owner" comes after the named owners, with the same listed and selected rules.
  const unowned = selectedOwner === null || shown.some(agent => !agent.owner) ? [null] : [];
  const choices = ['', ...[...owners].sort(), ...unowned], select = el('owner-filter');
  // Issue #438: the 5 second poll does not draw the same choices again, else it closes an open list.
  if (sectionChanged('owner-filter', choices)) {
    select.replaceChildren();
    for (const owner of choices) {
      const option = text('option', owner === null ? 'No owner' : owner || 'All owners'); option.value = ownerValue(owner);
      select.append(option);
    }
  }
  select.value = ownerValue(selectedOwner);
  select.onchange = () => {
    const chosen = choices.find(owner => ownerValue(owner) === select.value);
    selectedOwner = chosen === undefined ? '' : chosen; render();
  };
}
let profileAgent = null, profileClose = null;
function hideProfile() {
  if (!fullDetails) return;
  profileAgent = null; profileClose = null; drawn.delete('profile'); el('agent-card').hidden = true; el('agent-card').replaceChildren();
}
// Issue #158: a row opens the card and the focus moves to Close; a poll redraw does not move the focus.
function openProfile(agent) {
  profileCard(agent);
  profileClose?.focus();
}
// Issue #158: Escape closes an open card and puts the focus back on the fleet row of its agent.
function closeProfileByKey(event) {
  if (!fullDetails || profileAgent === null) return;
  event.preventDefault();
  const id = profileAgent;
  hideProfile();
  Array.from(el('fleet').children).find(row => row.dataset.anchor === id)?.focus();
}
// A poll keeps an open card and shows the fresh snapshot; a gone agent closes it.
function refreshProfile() {
  if (!fullDetails || profileAgent === null) return;
  const agent = agents.find(item => item.agent_id === profileAgent);
  if (agent) { profileCard(agent); return; }
  // A gone agent while the focus is on Close would drop the focus to the page body: move it to the Fleet heading.
  const lost = profileClose !== null && document.activeElement === profileClose;
  hideProfile();
  if (lost) { const heading = el('fleet-heading'); heading.tabIndex = -1; heading.focus(); }
}
function profileCard(agent) {
  if (!fullDetails) return;
  profileAgent = agent.agent_id;
  const card = el('agent-card'); card.hidden = false;
  // Issue #149: an open card with the same text is not drawn again.
  if (!sectionChanged('profile', [repository, agent, display(agent.agent_id), timeLabel(agent.last_seen), (agent.events || []).map(event => timeLabel(event.ts))])) return;
  card.replaceChildren();
  const close = text('button', 'Close profile'); close.onclick = hideProfile; card.append(close); profileClose = close;
  card.append(text('h3', display(agent.agent_id)), text('p', 'Agent ID: ' + agent.agent_id));
  for (const [key, label] of [['owner', 'owner'], ['contact', 'contact'], ['purpose', 'purpose'], ['profile_groups', 'profile groups'], ['role', 'role']])
    card.append(text('p', label + ': ' + (Array.isArray(agent[key]) ? agent[key].join(', ') : agent[key] || 'Unknown')));
  const seen = text('p', 'Last activity: '); seen.append(time(agent.last_seen)); card.append(seen);
  card.append(text('h3', 'Tokens'));
  for (const token of agent.tokens || []) {
    const item = document.createElement('div'); item.className = 'card';
    for (const key of ['token_id', 'role', 'state', 'issued_at', 'issued_by', 'expires_at'])
      item.append(text('p', key + ': ' + (token[key] || 'Unknown')));
    card.append(item);
  }
  card.append(text('h3', 'Live leases'));
  for (const lease of agent.live_leases || []) {
    const item = text('p', ''); item.append(leaseLink(lease.key), text('span', ' · age ' + Math.floor(lease.age_ms / 60000) + ' min')); card.append(item);
  }
  card.append(text('h3', 'Last 10 events'));
  for (const event of agent.events || []) {
    const item = text('p', event.event + ' · '); item.append(time(event.ts)); card.append(item);
  }
}
el('agent-help').onclick = () => {
  const panel = el('agent-help-panel'); panel.hidden = !panel.hidden;
  el('agent-help').setAttribute('aria-expanded', String(!panel.hidden));
};
for (const command of [
  'coor admin alias set <agent-id> <name>',
  'coor admin alias remove <agent-id>',
  'coor token revoke --agent <agent-id> --reason "<why>"',
]) {
  const row = document.createElement('p'), code = text('code', command), copy = text('button', 'Copy');
  copy.setAttribute('aria-label', 'Copy ' + command);
  copy.onclick = () => { void (async () => {
    try { await navigator.clipboard.writeText(command); copy.textContent = 'Copied'; }
    catch { setStatus('Copy failed. Select the command and copy it.'); }
  })(); };
  row.append(code, text('span', ' '), copy); el('agent-help-commands').append(row);
}
`;
