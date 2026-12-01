// Responsive console layout using CSS media queries and HTML details from W3C CSS and WHATWG HTML.
export const webConsoleMobile = String.raw`
[hidden]{display:none!important}
.console-header{display:flex;flex-wrap:wrap;gap:12px;align-items:end}
.console-header label{display:flex;flex-direction:column;min-width:0;max-width:100%}
.console-header input,.console-header select{max-width:100%}
.console-header p{margin:0;overflow-wrap:anywhere}
.filter-disclosure>summary{display:none}
.role-chips{display:flex;flex-wrap:wrap;gap:8px;max-width:100%;overflow-x:auto;padding:3px;align-items:center}
.role-chips .chip{flex:none}
.mobile-sort{display:none}
button,input,select,summary,a{touch-action:manipulation}
button,select,time[tabindex],a{min-width:44px}
button,input:not([type="checkbox"]),select,summary{min-height:44px}
a{display:inline-flex;align-items:center;min-height:44px;max-width:100%;overflow-wrap:anywhere}
input[type="checkbox"]{width:24px;height:24px;vertical-align:middle}
.filters label{min-height:44px;display:flex;align-items:center;gap:6px;max-width:100%}
.filters input{min-width:0;max-width:100%}
time[tabindex]{cursor:pointer;display:inline-flex;align-items:center;min-height:44px}
time:focus-visible,summary:focus-visible{outline:2px solid var(--fg)}
@media(max-width:700px){
 body{padding:12px}
 input,textarea,select{font-size:16px}
 .console-header>label{flex:1 1 140px}
 .console-header>button{flex:1 1 100%}
 .filter-disclosure>summary{display:list-item;padding:12px}
 .filter-disclosure:not([open])>.filters{display:none}
 .filters{padding:8px 0;gap:8px}
 .filters>label{flex:1 1 100%}
 .filters label input:not([type="checkbox"]){flex:1;width:100%}
 .role-chips{width:100%;flex-wrap:nowrap}
 .mobile-sort{display:flex;gap:8px;align-items:center}
 .mobile-sort select{flex:1;min-width:0}
 .table-wrap{overflow:visible}
 table,tbody,tr,td{display:block;width:100%;min-width:0}
 thead{display:none}
 tr{background:var(--card);border:1px solid var(--line);border-radius:10px;margin:8px 0;padding:8px}
 td,td:first-child,td:last-child{border:0;border-radius:0;padding:4px;background:transparent}
 td:first-child{font-weight:600;font-size:16px}
 td[data-label]::before{content:attr(data-label) ': ';color:var(--mut);font-weight:400}
 td:last-child>span{display:inline-block;max-width:100%;overflow-wrap:anywhere}
 .card{min-width:0;max-width:100%}
 .card:not([open])>summary{display:block;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;min-width:0;padding:10px 0}
 .card:not([open])>summary>*{display:inline;white-space:nowrap}
 .card:not([open])>summary a{display:inline-flex;white-space:nowrap}
 .card[open]>summary{white-space:normal}
 .card[open] .message-body{white-space:pre-wrap}
 #send{width:100%;min-width:0}
 #send label{display:block;width:100%;margin:8px 0}
 #send input,#send select,#send textarea,#send button{width:100%;max-width:100%;min-width:0}
 #send textarea{min-height:120px}
}
`;
