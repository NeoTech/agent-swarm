// Lease grids and accessible age markers from issues #133, #199 and #305; W3C CSS Grid and Flexbox, WCAG relative luminance.
export const webConsoleLeases = String.raw`
:root{--lease-amber:#805600;--lease-red:#a00000}
:root[data-theme="dark"]{--lease-amber:#ffd166;--lease-red:#ff8a8a}
@media(prefers-color-scheme:dark){:root[data-theme="auto"]{--lease-amber:#ffd166;--lease-red:#ff8a8a}}
table{table-layout:fixed}
th{white-space:nowrap}
th.col-agent{width:11rem}th.col-owner{width:5.5rem}th.col-role{width:6.5rem}th.col-seen{width:5.5rem}
th.col-version{width:0;padding:0;overflow:hidden}table:has(.version-amber,.version-red) th.col-version{width:12.5rem;padding:3px 8px}
#fleet td{padding:3px 8px;line-height:20px;vertical-align:baseline}
#fleet td:not(.col-leases){white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
#fleet td.col-version:empty{padding:0}
#fleet a,#fleet time[tabindex]{min-height:24px}
thead button{min-height:28px;padding:2px 6px}
.lease-line{display:grid;grid-template-columns:minmax(0,max-content) minmax(0,1fr) auto auto auto;align-items:center;gap:8px;min-width:0;width:100%;border-left:3px solid transparent;padding-left:6px;margin:1px 0}
.lease-key{min-width:0;overflow-wrap:anywhere;display:block;align-content:center;font-weight:600}
.lease-grouped>.lease-key::before{content:"\21B3  ";font-weight:400;color:var(--mut)}
.lease-kind{white-space:nowrap;color:var(--mut);font-size:12px}
.live-state,.name-warn{color:var(--mut);font-size:12px;margin-left:6px}
.github-title{min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.lease-chips{display:flex;gap:4px;min-width:0;overflow:hidden}
.github-label{display:inline-block;white-space:nowrap;font-size:11px;border:1px solid var(--line);border-radius:10px;padding:1px 6px}
.lease-age{white-space:nowrap;text-align:right;font-variant-numeric:tabular-nums}
.lease-age-yellow{--lease-tone:var(--lease-amber)}.lease-age-red{--lease-tone:var(--lease-red)}
.lease-line.lease-age-yellow,.lease-line.lease-age-red{border-left-color:var(--lease-tone)}
.lease-age-yellow>.lease-age,.lease-age-red>.lease-age{color:var(--lease-tone);font-weight:700}
.lease-expiry{color:var(--lease-tone,var(--fg));font-weight:600}
.lease-card>summary{display:block}
:root:not([data-dashboard]) body:has(#fleet .version-amber,#fleet .version-red){max-width:80rem}
@media(min-width:701px){
 #fleet .lease-line{display:flex;flex-wrap:wrap;row-gap:0}
 #fleet .lease-key{flex:0 0 auto;max-width:100%;overflow:hidden;white-space:nowrap;text-overflow:ellipsis;overflow-wrap:normal}
 #fleet .lease-line>.github-title{flex:1 1 0}
 #fleet .lease-line>.lease-chips{flex:1 1 0;max-width:max-content}
}
@media(max-width:700px){
 #fleet .lease-line,#leases .lease-card>summary .lease-line{display:grid;grid-template-columns:minmax(0,max-content) minmax(0,1fr) auto auto;gap:0 8px;white-space:normal}
 .lease-line>.lease-key{grid-column:1;grid-row:1}
 .lease-line>.lease-chips{grid-column:2;grid-row:1}
 .lease-line>.lease-kind{grid-column:3;grid-row:1}
 .lease-line>.lease-age{grid-column:4;grid-row:1}
 .lease-line>.github-title{grid-column:1/-1;grid-row:2}
 .lease-line>.github-title:empty{display:none}
 .lease-card:not([open])>summary{white-space:normal;overflow:visible}
}
`;
