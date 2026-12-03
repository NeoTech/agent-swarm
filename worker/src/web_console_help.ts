// Web console user instructions from issue #114; copy uses the W3C Clipboard API.
import consoleHelp from "./console_help_data.js";
const hashCommand =
  "python3 -c 'import getpass, hashlib; print(hashlib.sha256(getpass.getpass().encode()).hexdigest())'";

export const webConsoleHelp = `<details id="section-admin" class="console-section"><summary>Admin help</summary><section id="admin-help">
<h2>Web console users</h2>
<p>To add a user, ask the person to make a long generated password on their own machine.
Run this command at a hidden prompt. Send only the hash line to the admin through a private path.</p>
<pre id="hash-command">${hashCommand}</pre><button id="copy-command">Copy command</button>
<p>The admin adds one line for each person. Replace user and the hash placeholder:</p>
<pre id="hash-format">user:&lt;hash&gt;</pre><button id="copy-format">Copy line format</button>
<p>In Cloudflare, open Workers &amp; Pages → your worker → Settings → Variables and Secrets.
Edit the Secret COOR_WEB_CONSOLE_AUTH for view and send, or COOR_WEB_CONSOLE_VIEW for read-only access.
Keep the other users' lines. Select Deploy.</p>
<p>To remove a user, delete their line from both secrets and deploy.
To rotate a password, replace its hash and deploy.</p>
<p>User names have 1–32 lower-case letters, digits, dots, underscores or hyphens.
The first character must be a letter or digit. A name in both secrets is read-only.
Each user's sends are audited as web-console:&lt;user&gt;. These logins apply to all broker channels.</p>
<p>The hash is unsalted SHA-256. A short password can be guessed from its hash.
Use a long generated password. Treat the hash line as sensitive. Keep a copy in a password manager.</p>
<p><a href="https://github.com/NeoTech/agent-swarm/blob/main/docs/operator-runbook.md#web-console-users" target="_blank" rel="noopener noreferrer">Operator runbook: web console users</a></p>
<p id="copy-status" role="status"></p>
<h2>Roles</h2>${consoleHelp
  .filter((line) => !line.startsWith("Owner:"))
  .map((line) => `<p>${line}</p>`)
  .join("")}
<p>The "?" next to "Fleet role" in the filters shows the same role help.</p></section></details>`;

// Owner column help (#151): the "Owner:" lines of console_help.json, shown by the ⓘ button of the heading.
export const ownerHelpPanel = `<section id="owner-help-panel" class="card" hidden aria-label="Owner help">${consoleHelp
  .filter((line) => line.startsWith("Owner:"))
  .map((line) => `<p>${line.replace(/`([^`]+)`/g, "<code>$1</code>")}</p>`)
  .join("")}</section>`;

export const webConsoleHelpScript = `
el('owner-help').onclick = () => {
  const panel = el('owner-help-panel'); panel.hidden = !panel.hidden;
  el('owner-help').setAttribute('aria-expanded', String(!panel.hidden));
};
async function copyHelp(value) {
  try {
    await navigator.clipboard.writeText(value);
    el('copy-status').textContent = 'Copied.';
  } catch { el('copy-status').textContent = 'Copy is unavailable. Select and copy the text above.'; }
}
el('copy-command').onclick = () => { void copyHelp(${JSON.stringify(hashCommand)}); };
el('copy-format').onclick = () => { void copyHelp('user:<hash>'); };
`;
