// The one-line top bar and the light/dark button of the web console (NeoTech/agent-swarm#438); WHATWG HTML and DOM, Web Storage, the CSS media query prefers-color-scheme and SVG 1.1.
import { bellButton } from "./web_console_inbox.js";

/**
 * Set the saved theme before the first paint: the page puts this script in front of its style. Without a saved
 * choice, the static data-theme="auto" of the html element follows the system.
 */
export const themeBoot = `<script id="theme-boot">try { const saved = localStorage.getItem('theme'); if (saved === 'light' || saved === 'dark') document.documentElement.setAttribute('data-theme', saved); } catch { /* No storage: the system theme. */ }</script>`;

/** The links of the bar. The repository has no GitHub Pages site, so Docs is its README. */
const LINKS = [
  ["GitHub", "https://github.com/NeoTech/agent-swarm", "The coor repository on GitHub"],
  ["Docs", "https://github.com/NeoTech/agent-swarm#readme", "The coor documentation"],
  ["craftydevs.org", "https://craftydevs.org", "The Crafty Devs site"],
] as const;

const icon = (name: string, shape: string): string =>
  `<svg class="icon-${name}" viewBox="0 0 24 24" width="18" height="18" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">${shape}</svg>`;
/** Both icons are in the page and the style shows one, so the first paint has the correct icon too. */
const themeButton = `<button id="theme" aria-label="Switch between light and dark">${icon(
  "moon",
  '<path d="M20 14.5A8.5 8.5 0 0 1 9.5 4 8.5 8.5 0 1 0 20 14.5z"/>',
)}${icon(
  "sun",
  '<circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M2 12h2M20 12h2M5 5l1.4 1.4M17.6 17.6L19 19M5 19l1.4-1.4M17.6 6.4L19 5"/>',
)}</button>`;

export const topBar = (writable: boolean): string => `<header class="top-bar">
<div class="bar-start"><h1>coor console</h1>
<select id="channel" aria-label="Channel"><option value="">Other</option></select>
<span id="other-label"><input id="other" aria-label="Other channel" placeholder="owner/repo" required></span><button id="load" hidden>Open channel</button></div>
<nav class="console-nav" aria-label="Page sections"><a id="jump-fleet" href="#section-fleet">Fleet (0)</a><a id="jump-leases" href="#section-leases">Leases (0)</a><a id="jump-messages" href="#section-messages">Messages</a>${writable ? '<a id="jump-send" href="#section-send">Send</a><a id="jump-admin" href="#section-admin">Admin help</a>' : ""}</nav>
<div class="bar-end">${LINKS.map(
  ([label, url, title]) => `<a href="${url}" target="_blank" rel="noopener noreferrer" title="${title}">${label}</a>`,
).join("")}${bellButton}${themeButton}</div>
</header>`;

/** Definitions only: the page puts this script before the view script, which calls setupTheme. */
export const webConsoleBar = String.raw`
const systemDark = matchMedia('(prefers-color-scheme: dark)');
let themeChoice = 'auto';
const darkNow = () => themeChoice === 'dark' || (themeChoice === 'auto' && systemDark.matches);
function applyTheme(value) {
  themeChoice = ['light', 'dark'].includes(value) ? value : 'auto';
  document.documentElement.setAttribute('data-theme', themeChoice);
  const label = 'Switch to ' + (darkNow() ? 'light' : 'dark') + ' theme';
  el('theme').setAttribute('aria-label', label); el('theme').title = label;
}
function setupTheme() {
  try { applyTheme(localStorage.getItem('theme')); } catch { applyTheme('auto'); }
  // The system theme can change while the page is open: the icon follows by the style, the label here.
  systemDark.addEventListener('change', () => applyTheme(themeChoice));
  el('theme').onclick = () => {
    applyTheme(darkNow() ? 'light' : 'dark');
    try { localStorage.setItem('theme', themeChoice); } catch { /* Theme still applies when storage is disabled. */ }
  };
}
const pickedChannel = () => (el('channel').value || el('other').value).trim().toLowerCase();
// Issue #438: "Open channel" shows only while the picked channel is not the open one.
function updateOpenButton() {
  el('other-label').hidden = el('channel').value !== '';
  el('load').hidden = pickedChannel() === '' || pickedChannel() === repository;
}
`;

export const webConsoleBarStyle = String.raw`
.top-bar h1{font-size:18px;margin:0;white-space:nowrap}
.bar-start,.bar-end{display:flex;align-items:center;gap:8px;min-width:0}
.bar-end a{font-size:13px;white-space:nowrap;min-width:0;padding:0 4px}
#bell{white-space:nowrap}
#channel{min-width:6rem;max-width:15rem;text-overflow:ellipsis}#other{width:11rem;max-width:100%}
#theme{display:inline-flex;align-items:center;justify-content:center;padding:0}
.icon-sun,:root[data-theme="dark"] .icon-moon{display:none}:root[data-theme="dark"] .icon-sun{display:block}
@media(prefers-color-scheme:dark){:root[data-theme="auto"] .icon-moon{display:none}:root[data-theme="auto"] .icon-sun{display:block}}
:is(a,button,select,input):focus-visible{outline:2px solid var(--fg);outline-offset:1px}
.console-nav{display:flex;gap:14px;white-space:nowrap;overflow-x:auto;min-width:0}
.console-nav a{flex:none}
#inbox{scroll-margin-top:4rem}
@media(min-width:701px){
 .top-bar{position:sticky;top:0;z-index:10;display:flex;align-items:center;gap:16px;background:var(--bg);border-bottom:1px solid var(--line);padding:4px 0}
 .bar-start,.bar-end{flex:none}
 .console-nav{flex:1 1 0}
}
/* On a phone the bar does not fit one line: its parts are lines of the page, and only the section links stay on the screen. */
@media(max-width:700px){
 .top-bar{display:contents}
 .bar-start{flex-wrap:wrap}.bar-start h1{flex:1 1 100%}
 .bar-start #channel{flex:1 1 8rem;max-width:100%}
 .bar-end{justify-content:flex-end}
 .console-nav{position:sticky;top:0;z-index:10;background:var(--bg);border-bottom:1px solid var(--line);padding:4px 0}
}
`;
