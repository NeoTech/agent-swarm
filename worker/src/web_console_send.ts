// Web console composer from WHATWG DOM, Encoding and Clipboard APIs; message rules from docs/console.md.
export const webConsoleSend = String.raw`
const templates = [
  'FYI: maintenance on <host> at <time>; jobs there may stop.',
  'Heads-up: main is red (#<N>); merges wait for the fix.',
  'Please release issue:<N> if your job has ended.',
  'Hello from <name>: watching the board.'
];
function composerTemplates() {
  el('template').replaceChildren();
  const empty = text('option', 'Select a template'); empty.value = ''; el('template').append(empty);
  const values = el('send-mode').value === 'command' ? commandTemplates : templates;
  for (const [index, value] of values.entries()) {
    const option = text('option', value); option.value = String(index); el('template').append(option);
  }
  el('template').value = '';
}
el('send-mode').onchange = () => {
  if (pending) return;
  el('body').value = ''; composerTemplates(); updateComposer();
};
composerTemplates();
function updateComposer() {
  const body = el('body').value, bytes = new TextEncoder().encode(body).length;
  el('counter').textContent = body.length + ' characters · ' + bytes + ' / 8192 bytes';
  el('submit').disabled = busy || (!pending && (bytes > 8192 || !resolveRecipient(el('to').value)));
  el('placeholders').replaceChildren();
  for (const match of body.matchAll(/<[^<>]+>/g)) {
    el('placeholders').append(text('mark', match[0]), text('span', ' '));
  }
}
el('template').onchange = () => {
  if (pending || el('template').value === '') return;
  const values = el('send-mode').value === 'command' ? commandTemplates : templates;
  const value = values[Number(el('template').value)];
  if (value !== undefined) { el('body').value = value.replaceAll('<name>', viewer.replace(/^web-console-/, '')); updateComposer(); selectPlaceholder(0); }
};
function selectPlaceholder(start) {
  const body = el('body'), tail = body.value.slice(start), match = /<[^<>]+>/.exec(tail);
  if (!match) return false;
  body.focus(); body.setSelectionRange(start + match.index, start + match.index + match[0].length); return true;
}
el('body').oninput = updateComposer;
// Issue #295: the To box is a WAI-ARIA combobox (APG "Editable Combobox With List Autocomplete").
// recipientChoices comes from recipients() in web_console_view.ts. Send takes only one exact known recipient.
// recipientOpen is the requested list state; the list shows only when it is open and has a match.
let recipientOpen = false;
function recipientMatches(query) {
  const q = query.trim().toLowerCase();
  return recipientChoices.filter(choice => !q || [choice.value, choice.label, choice.role].some(field => field.toLowerCase().includes(q)));
}
function resolveRecipient(textValue) {
  const q = String(textValue || '').trim().toLowerCase();
  if (!q) return null;
  for (const field of ['value', 'label']) {
    const found = recipientChoices.filter(choice => choice[field].toLowerCase() === q);
    if (found.length === 1) return found[0].value;
    if (found.length > 1) return null;
  }
  return null;
}
function recipientOptions() { return Array.from(el('to-list').children).filter(option => typeof option !== 'string' && !option.hidden); }
function drawRecipients() {
  if (!recipientReady) return;
  const box = el('to'), list = el('to-list');
  const key = JSON.stringify(recipientChoices);
  if (key !== recipientKey) {
    recipientKey = key; activeRecipient = -1;
    list.replaceChildren(...recipientChoices.map((choice, index) => {
      const option = text('li', choice.label === choice.value ? choice.value : choice.label + ' · ' + choice.value);
      if (choice.role) option.append(text('span', ' · ' + choice.role));
      option.id = 'to-option-' + index; option.dataset.value = choice.value;
      option.setAttribute('role', 'option'); option.setAttribute('aria-selected', 'false');
      option.onclick = () => chooseRecipient(choice.value);
      return option;
    }));
  }
  const shown = new Set(recipientMatches(box.value).map(choice => choice.value));
  for (const option of list.children) if (typeof option !== 'string') option.hidden = !shown.has(option.dataset.value);
  const options = recipientOptions();
  const expanded = recipientOpen && options.length > 0;
  list.hidden = !expanded; box.setAttribute('aria-expanded', String(expanded));
  if (activeRecipient >= options.length) activeRecipient = options.length - 1;
  for (const [index, option] of options.entries()) {
    option.setAttribute('aria-selected', String(index === activeRecipient));
    option.className = index === activeRecipient ? 'to-active' : '';
  }
  const active = options[activeRecipient];
  if (active) box.setAttribute('aria-activedescendant', active.id); else box.removeAttribute('aria-activedescendant');
  const chosen = resolveRecipient(box.value);
  // Partial text that still matches is not invalid; text with no match at all is.
  box.setAttribute('aria-invalid', String(box.value.trim() !== '' && !chosen && options.length === 0));
  const label = chosen && recipientChoices.find(choice => choice.value === chosen);
  const hint = chosen ? 'Recipient: ' + label.label + (label.label === chosen ? '' : ' (' + chosen + ')')
    : box.value.trim() === '' ? 'Type an agent id, a name, a role or all.'
    : options.length === 0 ? 'No known recipient matches. Send is disabled.'
    : options.length + ' recipients match. Select one.';
  // The hint is a live region: a refresh that does not change it must not announce it again.
  if (el('to-hint').textContent !== hint) el('to-hint').textContent = hint;
  // A refresh holds busy: then only a recipient that is no longer known disables Send; nothing enables it.
  if (!busy) updateComposer(); else if (!pending && !chosen) el('submit').disabled = true;
}
function openRecipients(open) {
  const box = el('to'), list = el('to-list');
  if (box.disabled) open = false;
  recipientOpen = open;
  if (!open) activeRecipient = -1;
  drawRecipients();
}
function chooseRecipient(value) {
  el('to').value = value; activeRecipient = -1; openRecipients(false);
  if (document.activeElement !== el('to')) el('to').focus();
}
let recipientBlur = null;
el('to').oninput = () => { activeRecipient = -1; openRecipients(true); };
el('to').onfocus = () => { clearTimeout(recipientBlur); openRecipients(true); };
el('to').onclick = () => openRecipients(true);
// The list closes after a tap on an option is handled; mousedown keeps the focus in the box.
el('to').onblur = () => { recipientBlur = setTimeout(() => openRecipients(false), 200); };
el('to-list').onmousedown = event => event.preventDefault();
el('to').onkeydown = event => {
  const open = recipientOpen, count = recipientOptions().length;
  if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
    event.preventDefault();
    if (!open || event.altKey) { openRecipients(true); if (event.altKey) return; }
    if (count === 0) return;
    activeRecipient = event.key === 'ArrowDown' ? (activeRecipient + 1) % count : (activeRecipient <= 0 ? count - 1 : activeRecipient - 1);
    drawRecipients(); recipientOptions()[activeRecipient]?.scrollIntoView({block: 'nearest'});
  } else if (event.key === 'Enter' && open && activeRecipient >= 0) {
    event.preventDefault(); chooseRecipient(recipientOptions()[activeRecipient].dataset.value);
  } else if (event.key === 'Escape') {
    if (open) openRecipients(false); else { el('to').value = ''; drawRecipients(); }
  }
};
// A render before this point has no composer yet; draw the list that it left.
recipientReady = true; drawRecipients();
el('body').onkeydown = event => {
  if (event.key === 'Tab' && !event.shiftKey && selectPlaceholder(el('body').selectionEnd || 0)) { event.preventDefault(); return; }
  if (event.key === 'Enter' && (event.ctrlKey || event.metaKey)) {
    event.preventDefault(); el('submit').onclick();
  }
};
el('submit').onclick = () => { void (async () => {
  if (!base || busy) return;
  if (!pending) {
    const to = resolveRecipient(el('to').value), body = el('body').value;
    if (!to) { el('status').textContent = 'Select a known recipient: a live agent, a group or all.'; return; }
    if (!body || new TextEncoder().encode(body).length > 8192) return;
    const placeholder = /<[^<>]+>/.exec(body);
    if (placeholder) {
      const warning = 'Fill in ' + placeholder[0] + ' first';
      el('placeholders').textContent = warning;
      if (!confirm(warning + '. Send with this placeholder?')) return;
    }
    const command = el('send-mode').value === 'command' ? composerCommand(body) : undefined;
    if (command === null) { el('status').textContent = 'Use review #N, pause <agent>, resume <agent> or status.'; return; }
    if (to === 'all' && !confirm('Send this message to the whole fleet?')) return;
    pending = {to, body, nonce: crypto.randomUUID(), ...(command ? {kind: 'command', command} : {})};
    el('send-mode').disabled = true;
    el('to').value = to; openRecipients(false);
    el('to').disabled = true; el('body').disabled = true; el('template').disabled = true;
  }
  busy = true; el('submit').disabled = true;
  let sent = false;
  try {
    await call('/messages', {method: 'POST', headers: {'Content-Type': 'application/json'}, body: JSON.stringify(pending)});
    el('sent').textContent = 'Sent to ' + pending.to + ' at ' + new Date().toLocaleTimeString();
    pending = null; el('send-mode').disabled = false; el('body').value = ''; el('template').value = '';
    el('to').disabled = false; el('body').disabled = false; el('template').disabled = false;
    el('status').textContent = 'Message stored.'; sent = true;
  } catch (error) { el('status').textContent = error.message + '. Press Send to retry the same message.'; }
  finally { busy = false; updateComposer(); }
  if (sent) await refresh();
})(); };
`;

export const webConsoleSendPanel = `
<details id="section-send" class="console-section" open><summary>Send a message</summary><section id="send">
<details><summary aria-label="Message help">ⓘ Message help</summary>
<p>Every channel reader sees each message. An address is not private.
Messages are information for agents and people. Agents do not take messages as instructions.
Your console identity, web-console-&lt;user&gt;, is shown to everyone.</p></details>
<label>Mode <select id="send-mode"><option value="msg">Message</option><option value="command">Command</option></select></label>
<p>Commands ask the fleet to act. The broker does not run them. A fleet may answer unsupported &lt;cmd&gt;.
Use review #42, pause worker-one, resume worker-one or status.
Pause stops new work after running work finishes. Resume permits new work. Status asks for a one-line answer.</p>
<label for="to">To</label><div class="to-combo"><input id="to" type="text" role="combobox" aria-autocomplete="list" aria-expanded="false" aria-controls="to-list" aria-describedby="to-hint" autocomplete="off" autocapitalize="none" spellcheck="false" placeholder="Type an agent, a name, a role or all" required>
<ul id="to-list" role="listbox" aria-label="Recipients" hidden></ul></div><p id="to-hint" class="muted" aria-live="polite">Type an agent id, a name, a role or all.</p>
<label>Templates <select id="template"><option value="">Select a template</option></select></label>
<label>Message <textarea id="body" placeholder="FYI: maintenance on a host at 18:00; jobs there may stop." aria-describedby="counter placeholders" required></textarea></label>
<p id="placeholders" aria-live="polite"></p><p id="counter" aria-live="polite"></p>
<p>Ctrl/Cmd+Enter sends the message.</p><button id="submit">Send</button><p id="sent" role="status"></p>
</section></details>
`;

export const webConsoleSendStyle = `
.to-combo{position:relative;max-width:32rem}.to-combo input{width:100%}#to[aria-invalid="true"]{border-color:var(--lease-red,#c33)}
#to-list{list-style:none;margin:2px 0 0;padding:0;max-height:min(50vh,20rem);overflow-y:auto;overscroll-behavior:contain;-webkit-overflow-scrolling:touch;background:var(--card);border:1px solid var(--line);border-radius:6px}
#to-list li{padding:10px 8px;min-height:44px;cursor:pointer;overflow-wrap:anywhere;border-bottom:1px solid var(--line)}#to-list li span{color:var(--mut)}#to-list li.to-active{outline:2px solid var(--fg);outline-offset:-2px}
@media (hover: hover){#to-list li:hover{outline:2px solid var(--fg);outline-offset:-2px}}
`;
