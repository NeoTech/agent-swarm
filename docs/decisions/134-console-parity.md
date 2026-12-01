# 134: Terminal console parity

Status: proposed - waits for the maintainer.

## Choice

Use the existing console snapshot for presence, aliases, leases and messages.
Read the public `/health` route at startup and on each feed update. Use its
version and commit in the header. Compare versions with the existing Semantic
Versioning parser. Show `run coor self-update` when the broker is newer.

Use Jiff for portable local time. This optional dependency has the MIT or
Unlicense licence. Enable it only with the console feature. Keep broker time
as the source for lease ages. Yellow starts at two hours. Red starts at four
hours. Local time includes the date and time zone in the fleet. Message rows
use local hours, minutes and seconds to keep text visible at 100 columns.

Keep one compact row per message. Enter opens the selected message as pretty
JSON with colours. Page Up and Page Down select older and newer messages.
Keep terminal control characters out of all remote text.

Save search, agent ID, role, message kind and the services choice in
`console.toml` in the configured coor home on exit. Save no messages, drafts
or credentials there. Read the file before the terminal starts. Report an
invalid file as a configuration error. Clear resets search, agent, role and
message kind. It keeps the services choice.

Use the broker agent ID for sending. The recipient picker shows aliases but
keeps the ID as its value. F2 selects a template. Refuse a send while any
placeholder remains. Keep the existing broadcast confirmation and retry key.
Disable sending when a snapshot reports viewer or reader access. Current
GitHub console login still requires admin or maintain permission.

Use one embedded JSON list for generic role help in the web and terminal
consoles. Help uses a full-width panel. This gives both consoles the same
text without a request for documentation.

## Other choices

Do not add a new stream or lease protocol. The existing snapshot has the
required data. Do not query GitHub from the renderer. The issue lists lease
titles, Seen acknowledgments and operator commands as later work in
issues #125, #133, #131, #129 and #132. This change does not implement those items.

Do not use Chrono. The dependency gate refuses its unmaintained advisory.
Do not write a platform-specific time conversion. Jiff supplies the same
API on Windows, Linux and macOS. Do not keep terminal filters in browser
storage or in the credentials file.

## Checks and limits

Use Ratatui TestBackend snapshots at 100 and 160 columns on light and dark
palettes. Normalize local timestamps in snapshots. Check colour boundaries
and send and filter behaviour separately. Use generated temporary homes.
No test needs a real credential or a Cloudflare account.

The console adds one public health request for each 30-second feed update.
A 15-minute idle session adds about 30 health requests and one startup
request. A backlog can cause more requests. This change does not measure
Cloudflare billing or test a live deployment.
