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
  el('submit').disabled = busy || (!pending && bytes > 8192);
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
el('body').onkeydown = event => {
  if (event.key === 'Tab' && !event.shiftKey && selectPlaceholder(el('body').selectionEnd || 0)) { event.preventDefault(); return; }
  if (event.key === 'Enter' && (event.ctrlKey || event.metaKey)) {
    event.preventDefault(); el('submit').onclick();
  }
};
el('submit').onclick = () => { void (async () => {
  if (!base || busy) return;
  if (!pending) {
    const to = el('to').value, body = el('body').value;
    if (!to || !body || new TextEncoder().encode(body).length > 8192) return;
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
<label>To <select id="to" required><option value="">Select a recipient</option></select></label>
<label>Templates <select id="template"><option value="">Select a template</option></select></label>
<label>Message <textarea id="body" placeholder="FYI: maintenance on a host at 18:00; jobs there may stop." aria-describedby="counter placeholders" required></textarea></label>
<p id="placeholders" aria-live="polite"></p><p id="counter" aria-live="polite"></p>
<p>Ctrl/Cmd+Enter sends the message.</p><button id="submit">Send</button><p id="sent" role="status"></p>
</section></details>
`;
