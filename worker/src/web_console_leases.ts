// Lease grids and accessible age markers from issue #133, W3C CSS Grid and WCAG relative luminance.
export const webConsoleLeases = String.raw`
:root{--lease-amber:#805600;--lease-red:#a00000}
:root[data-theme="dark"]{--lease-amber:#ffd166;--lease-red:#ff8a8a}
@media(prefers-color-scheme:dark){:root[data-theme="auto"]{--lease-amber:#ffd166;--lease-red:#ff8a8a}}
table{table-layout:fixed}
th{white-space:nowrap}
th:nth-child(1){width:24%}th:nth-child(2){width:14%}th:nth-child(3){width:14%}
td:nth-child(-n+3){white-space:nowrap;overflow:hidden;text-overflow:ellipsis;min-width:7rem}
.lease-line{display:grid;grid-template-columns:minmax(0,auto) minmax(0,1fr) minmax(0,1fr) auto;align-items:center;gap:8px;min-width:0;width:100%;border-left:3px solid transparent;padding-left:6px;margin:4px 0}
.lease-key{min-width:0;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;display:block;align-content:center}
.github-title{min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.lease-chips{display:flex;gap:4px;min-width:0;overflow:hidden}
.github-label{display:inline-block;white-space:nowrap;font-size:11px;border:1px solid var(--line);border-radius:10px;padding:1px 6px}
.lease-age{white-space:nowrap;text-align:right;font-variant-numeric:tabular-nums}
.lease-age-yellow{--lease-tone:var(--lease-amber)}.lease-age-red{--lease-tone:var(--lease-red)}
.lease-line.lease-age-yellow,.lease-line.lease-age-red{border-left-color:var(--lease-tone)}
.lease-age-yellow>.lease-age,.lease-age-red>.lease-age{color:var(--lease-tone);font-weight:700}
.lease-expiry{color:var(--lease-tone,var(--fg));font-weight:600}
.lease-card>summary{display:block}
@media(max-width:700px){
 td:nth-child(-n+3){white-space:normal;overflow-wrap:anywhere}
 #fleet .lease-line,#leases .lease-card>summary .lease-line{display:grid;grid-template-columns:minmax(0,auto) minmax(0,1fr) auto;white-space:normal}
 .lease-line>.lease-key{grid-column:1;grid-row:1}
 .lease-line>.lease-age{grid-column:3;grid-row:1}
 .lease-line>.github-title{grid-column:1/-1;grid-row:2}
 .lease-line>.lease-chips{grid-column:2;grid-row:1}
 .lease-line>.github-title:empty{display:none}
 .lease-card:not([open])>summary{white-space:normal;overflow:visible}
}
`;
