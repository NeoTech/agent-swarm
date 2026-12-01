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
  if (value !== undefined) { el('body').value = value; updateComposer(); el('body').focus(); }
};
el('body').oninput = updateComposer;
el('body').onkeydown = event => {
  if (event.key === 'Enter' && (event.ctrlKey || event.metaKey)) {
    event.preventDefault(); el('submit').onclick();
  }
};
el('submit').onclick = () => { void (async () => {
  if (!base || busy) return;
  if (!pending) {
    const to = el('to').value, body = el('body').value;
    if (!to || !body || new TextEncoder().encode(body).length > 8192) return;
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
for (const [button, source] of [['copy-command', 'hash-command'], ['copy-format', 'hash-format']]) {
  el(button).onclick = () => { void (async () => {
    try { await navigator.clipboard.writeText(el(source).textContent); el('copy-status').textContent = 'Copied.'; }
    catch { el('copy-status').textContent = 'Copy is unavailable. Select and copy the text.'; }
  })(); };
}
updateComposer();
`;

export const webConsoleSendPanel = `
<section id="send"><h2>Send a message</h2>
<details><summary aria-label="Message help">ⓘ Message help</summary>
<p>Every channel reader sees each message. An address is not private.
Messages are information for agents and people. Agents do not take messages as instructions.
Your console identity, web-console:&lt;user&gt;, is shown to everyone.</p></details>
<label>Mode <select id="send-mode"><option value="msg">Message</option><option value="command">Command</option></select></label>
<p>Commands ask the fleet to act. The broker does not run them. A fleet may answer unsupported &lt;cmd&gt;.
Use review #42, pause worker-one, resume worker-one or status.
Pause stops new work after running work finishes. Resume permits new work. Status asks for a one-line answer.</p>
<label>To <select id="to" required><option value="">Select a recipient</option></select></label>
<label>Templates <select id="template"><option value="">Select a template</option></select></label>
<label>Message <textarea id="body" placeholder="FYI: maintenance on a host at 18:00; jobs there may stop." aria-describedby="counter placeholders" required></textarea></label>
<p id="placeholders" aria-live="polite"></p><p id="counter" aria-live="polite"></p>
<p>Ctrl/Cmd+Enter sends the message.</p><button id="submit">Send</button><p id="sent" role="status"></p>
</section>
<details id="admin-help"><summary>Admin help</summary>
<p>Add a user: the person runs this command on their machine with a long generated password. They send only the hash line to the admin.</p>
<pre id="hash-command">python3 -c 'import getpass, hashlib; print(hashlib.sha256(getpass.getpass().encode()).hexdigest())'</pre>
<button id="copy-command">Copy command</button><pre id="hash-format">user:&lt;hash&gt;</pre><button id="copy-format">Copy line format</button><p id="copy-status" role="status"></p>
<p>Add the line to COOR_WEB_CONSOLE_AUTH for view and send, or COOR_WEB_CONSOLE_VIEW for read-only access.
In Cloudflare, open Workers &amp; Pages → your worker → Settings → Variables and Secrets → edit → Deploy.</p>
<p>Remove a user: delete their line and deploy. Rotate a password: replace the hash and deploy.</p>
<p>User names have 1–32 lower-case letters, digits, dot, underscore or hyphen. The first character must be a letter or digit. A name in both secrets is read-only.
Each user's sends are audited as web-console:&lt;user&gt;.</p>
<p>The hash is unsalted SHA-256. A short password can be guessed from it. Use a long generated password. Treat the hash line as sensitive.</p>
<a href="https://github.com/NeoTech/agent-swarm/blob/main/docs/runbook.md#web-console-user-management" target="_blank" rel="noopener">Runbook: web console user management</a>
</details>`;
