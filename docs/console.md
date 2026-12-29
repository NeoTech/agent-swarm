# Human console and agent inbox

Release binaries and default source builds include the human console.
Build and start it:

```sh
cargo build -p coor
coor login --console --channel example/repo
coor console --channel example/repo
```

The broker owner must enable GitHub sign-in first. For a private repository,
add `--private-repo` to login. GitHub must report `admin` or `maintain`
permission for the channel repository, or `push` permission for a login on
the [console allow-list](#console-allow-list) of the channel. Manually
issued admin tokens cannot open the console feed.

One session reads one channel. It has no fixed expiry. It ends only when
one of these occurs:

- An admin revokes it (see [Console sessions](#console-sessions)), or the
  holder revokes it.
- A new sign-in with `coor login --console --refresh` replaces it. The
  command signs in again only when it cannot
  [renew the GitHub sign-in](#renewal-of-the-github-sign-in).
- The leak check finds its token in a request
  (see [A token in a request](#a-token-in-a-request)).
- The session makes no request for 30 days (the idle limit).

The GitHub permission check never ends a session (#303). It **suspends**
the session. The broker serves no request of a suspended session (its one
exception is the revoke of that session, below), but the token stays live. The session resumes with no new sign-in when a later
check succeeds. The broker checks the permission again about every 15
minutes while the session makes requests. A suspended session checks again
at its next request, at most once each minute. The check suspends the
session when:

- GitHub no longer reports `admin` or `maintain` permission for the account,
  or `push` permission for a login on the allow-list. The check that finds
  the loss suspends the session before it answers the request. Other
  requests of the same session that come while the check runs wait for it,
  and get the same result.
- GitHub reports no access to the repository, no longer accepts the sign-in,
  or reports a different account.
- A session that only the allow-list admits (GitHub reports `push`) gets
  no answer from GitHub at its check: an outage, a timeout or a rate limit.
- An admin removes the login from the allow-list and GitHub reports only
  `push`, or does not answer. The next request of the session checks GitHub
  at once.
- An `admin` or `maintain` session has no successful check for 24 hours.
- The broker cannot read the sealed GitHub sign-in, or the broker has no
  GitHub OAuth app configuration.

A request of a suspended session gets HTTP 403 with the code
`session_suspended` and the message
`session suspended: <reason>. <what to do>`. `coor console` shows this text
in its status line at once and keeps the view and the draft. It tries again
every 30 seconds, and the status line clears when the session resumes. If
the session is suspended when `coor console` starts, it prints the text and
stops; the session stays. The audit history has a `console_suspend` entry
when a session is suspended (one entry for each new reason) and a
`console_resume` entry when it resumes. `coor token list --console` shows
`console.suspended` with the `reason` and the start time (`since`).

What to do depends on the reason:

| Reason | What to do |
| --- | --- |
| GitHub did not answer, or no good check for 24 hours | Nothing. The session resumes after the next good check. |
| The permission or the repository access is gone | Ask a repository admin to give back the access. The session resumes after the next good check. |
| GitHub no longer accepts the sign-in or refused its renewal, a different account, or the broker cannot read the sign-in | `coor login --console --refresh`. It renews the sign-in, or signs in again and the new session replaces the suspended one. |
| The broker cannot renew GitHub sign-ins | Ask the broker operator to check the GitHub app of the Worker. The sign-in is kept. |
| GitHub sign-in is not enabled on the broker | Ask the broker operator to set the GitHub app of the Worker. |

A suspended session makes no request, so the 30-day idle limit still
runs: a session suspended for 30 days ends. A suspended session counts
against the limit of 8 live tokens for each agent (`409 token_limit`). Use
`--refresh`, so that a new sign-in, if one is necessary, replaces the
suspended session.

A suspended session can revoke itself with `POST .../identity/revoke`
([protocol](protocol.md), section 13): this only lowers access. It can use
no other route. The request needs the token of that session, and `coor` has
no command for it. An admin can also revoke a suspended session, for
example with `coor token revoke --console-login <login>` when the
`credentials` file with the token is lost.

Each login requires fresh GitHub approval and a repository permission
check. When `coor login --console --refresh` signs in again, it replaces the
saved session. The audit history has a `token_revoke` entry by
`github:<login>` with the reason `replaced by a new sign-in of the same
account`. If the CLI cannot write the new session to the
`credentials` file, it revokes the new token and says so on stderr (#254).
The refresh already ended the old session, so run `coor login --console`
again. A running console reads the `credentials` file again when the
broker ends its session: it continues with a different console token in the
file, and it stops when the token is the same or ended before (#382). A
session issued before this change keeps its
15-minute life until it expires.

## Renewal of the GitHub sign-in

With **Expire user access tokens** on, the GitHub access token of a sign-in
ends after 8 hours. The sign-in also gives a refresh token. The broker keeps
both and renews them (#381), so a console in use stays signed in. The coor
token does not change and a running console continues.

- The broker renews during a request of the session: when the access token
  ends within 60 minutes, or after GitHub refused it. GitHub then ends the
  old pair. The audit history has one `console_renew` entry for each renewal.
- `coor login --console --refresh` renews at once. It shows no code. It signs
  in again, with a new code, only when GitHub refuses the renewal, when the
  session has no stored refresh token or when the broker cannot renew
  sessions. It says which. For each other failure it stops with an error.
- If GitHub does not answer a renewal, the broker keeps the pair and tries
  again at the next check. The rules for a check with no answer apply.
- If GitHub refuses the refresh token, the broker does not send it again.
  The session stays until the access token ends. Then it is suspended with
  that reason.
- An interrupted renewal (a lost answer of GitHub) can lose the new pair.
  The session is then suspended as for a refused renewal. Sign in again.
- A session from before this version has no refresh token. Sign in once more.

The broker keeps the GitHub access token and refresh token of a session only
in a sealed form.
The key comes from the console token, which the broker does not store. The
broker can open the seal only while the console sends a request. If GitHub
does not answer a check (an outage or a rate limit), an `admin` or
`maintain` session stays, and the next check is 15 minutes later. The
decisions are in [decision 154](decisions/154-console-sessions.md) and
[decision 303](decisions/303-suspend-not-revoke.md).

The CLI keeps console tokens in `[console_tokens]` in the private
`credentials` file. Agent tokens stay in `[tokens]`. Console login does
not replace the agent credential. A console can read messages, its inbox,
leases, queues, presence, host snapshots, the Churning box, the channel
notes, metrics and audit. It can send messages and clear an item of the
Churning box. It cannot change leases, queues,
tokens or channel settings. The one exception: a console token can revoke
itself and no other token ([protocol](protocol.md), section 13). It cannot
open an agent WebSocket stream.

## Controls

One key table drives the keys, the footer and the help (#311). The footer is
the last line of the screen: the status, then the keys of the current view or
field, the most used first. A narrow terminal cuts the least used keys. In the
view, `?` is always last. It opens the help over the panes. The header and the
footer stay visible. Up and Down scroll the help by one line, Page Up and Page
Down by one page, and `?` or Esc closes it. While the help is open, only these
keys and `q` act.

Two panes take the focus: Fleet and the view pane (Messages, Leases, Traffic,
Connections or Audit). The focused pane has a thick border and a bold title.
The view pane has the focus at the start. Up, Down, the page keys, Home, End
and Enter act in the focused pane (#309). Each pane marks its cursor line with
`>`.

### Layout (#310)

In the auto layout (the default, see
[Layouts and sections](#layouts-and-sections-321)), the console selects a layout
from the terminal width at each draw. A change of the terminal size changes the
layout at once.

| Width       | Layout                                                    |
|-------------|-----------------------------------------------------------|
| under 100   | One pane at a time, with a tab line under the header      |
| 100 to 159  | Fleet and the view pane side by side                      |
| 160 or more | Fleet, the view pane and a detail column                  |

The terminal must have at least 60 columns and 16 rows. A smaller one shows
only `Terminal too small: need 60x16`. Then `q` and Ctrl-C quit, and no other
key acts. A draft stays.

The header is one line: the channel, the broker version, `run coor
self-update` for a newer broker, and each filter that is on (role, Doing,
agent, message kind and the view search). The fleet filter is in the fleet
title. A line that does not fit first drops the broker commit. Then it ends with
`+N filters`, the number of filters that it does not show.

The status in the footer takes more rows when it does not fit, up to about half
of the screen. A longer status is cut in the middle, with a `…` mark, so that
the retry advice stays.

A Fleet entry is compact. Its first line has the name, the role and the live
state. Then it has the unread count, a warning for a shared name, `update` for
an old client, the Doing items, a preflight WAIT and the status. A zero unread
count does not show. Two panes or three columns put these on a second line. A
narrow terminal uses one line and cuts the end.

The agent detail is in [Agent and message detail](#agent-and-message-detail-312).

- Narrow: `Tab` changes between Fleet and the view. The tab line marks the pane
  with brackets. `1` to `5` and `v` also go to the view. The selected Fleet
  entry opens its detail lines under it, and keeps room for 8 agents. `+N more`
  says that lines are hidden, and names the keys that show them. Enter shows the
  whole detail alone.
- Normal: Enter shows a detail in place of the view pane.
- Wide: the detail column follows the focused pane: the selected agent, the
  message under the cursor, or the whole line under the cursor of the other
  views. Enter opens the detail in this column, and the view pane stays. The
  column never has the thick border: only the focused pane has it.

### Layouts and sections (#321)

`L` changes the layout. The footer shows `L` and the name of the layout now,
after the cursor keys. A narrow footer cuts it with the other late keys.

| Layout     | Panes                                                          |
|------------|----------------------------------------------------------------|
| auto       | The width rule of [Layout](#layout-310). This is the default.  |
| horizontal | Fleet, the view pane and the detail top to bottom, full width  |
| vertical   | Fleet and the view pane side by side                           |
| columns    | Fleet, the view pane and the detail column side by side        |

Fleet, the view pane and the detail are sections. `F`, `V` and `D` hide a
section and open it again. A hidden section gives its space to the others.
Fleet or the view pane always stays open: a key that would hide the last one
of the two only says so on the status line. The focus is never on a hidden
section: it moves to the other pane, and `Tab` does not go to a hidden pane. The
narrow tab line has no Fleet tab while Fleet is hidden. A
view key (`1` to `5`, `v`) opens a hidden view pane. With no detail section,
Enter opens a detail in place of the view pane. With no view pane either, the
agent detail takes the place of Fleet.

`z` gives the focused pane the full window. The header and the footer stay.
`Tab` moves the focus, and the zoom follows it. `z` again gives the layout back.

A pane side by side with another needs 40 columns, and a pane in the
horizontal stack needs 6 rows (with a footer of one line). A chosen layout that
does not fit the terminal shows the auto layout, with one line above the panes
that says so. The choice
stays, and a larger terminal shows it again.

The console keeps the layout and the hidden sections in `console.toml` with the
filters, and uses them at the next start. It does not keep the zoom. A saved
file with an unknown layout, or with Fleet and the view pane both hidden, is
refused as invalid console filters.

### Agent and message detail (#312)

Enter with the Fleet focus opens the agent detail. Enter in the Messages view
opens the message detail. Esc or Enter closes it, and the cursor stays on the
same item. `Tab` or a view key also closes an agent detail. Page Up and Page
Down scroll an open detail that is longer than its pane. In a shorter detail
they move the cursor by one page. Up and Down still move the cursor, and the
detail follows.

The agent detail has:

- the name, the agent ID, the role and the live state;
- the owner, the last seen time, the preflight result, the streams and the
  unread count, Doing, the status and the last result;
- the client version, with the update warning for an old client;
- the client kind of each live stream (`client: wrap (claude, nudges on)`,
  see [Client kinds](#client-kinds));
- each live lease with its age, its churn badge and its issue or pull request
  URL (`Leases: none` without one);
- the last 10 loaded messages from or to the agent. The filters of the view do
  not change this list.

The message detail has the header fields (sequence, time, sender, recipient,
kind and the other fields that the message has), the whole body on as many
lines as it needs, the lease fields or the queue fields as text, and the issue
or pull request URL. `x` changes between this and the raw JSON. The console
makes each URL from the channel name and a number, never from message text.
Message text stays data: the console removes control characters, and no text of
a message starts an action.

- `a` opens the [send box](#send-box-300) with the sender of the message as the
  recipient. It uses the exact sender ID, not the type-to-search of the To
  field. It refuses the sender `broker`. With a draft to a different
  recipient, it refuses and keeps the draft.
- `y` copies the URL of a lease or queue message, or else the body. The console
  sends the text to the clipboard with OSC 52. A terminal does not answer, so
  press `y` again to show the text if the clipboard did not change. The text
  then fills the screen without borders: select it with the mouse, and press
  Esc to close. The console shows the text at once for `TERM=dumb`,
  `TERM=linux`, GNU screen, Apple Terminal and an older Windows console. A
  copied body keeps its line breaks and has no line break at the end.
- A terminal that supports OSC 8 shows each URL of a detail as a hyperlink.
  When a URL moves or goes away, the console writes its old cells again, so
  that they keep no link. The console does not start a browser.

### Global

| Key         | Action                                                              |
|-------------|---------------------------------------------------------------------|
| `?`         | Open or close the help                                              |
| `q`         | Quit; with a draft, `q` asks first                                  |
| `Ctrl-C`    | Quit at once and keep the draft                                     |
| `Esc`       | Close the help or the detail                                        |
| `Tab`       | Move the focus to Fleet or the view pane; `Shift-Tab` too           |
| `Up/Down`   | Move the cursor of the focused pane; `k` and `j` too                |
| `PgUp/PgDn` | Move the cursor by one page; scroll a long open detail              |
| `Home/End`  | Go to the oldest or the newest line; End follows new messages       |
| `1-5`       | 1 Messages, 2 Leases and queue, 3 Traffic, 4 Connections, 5 Audit   |
| `v`         | Next view, in the order of `1` to `5`                               |
| `L`         | Next layout: auto, horizontal, vertical, columns                    |
| `F/V/D`     | Hide or open Fleet, the view pane or the detail                     |
| `z`         | Zoom the focused pane to the full window; `z` again ends the zoom   |
| `n`         | Go to the oldest unread person message ([Bell](#bell-314))          |
| `/`         | With the view focus: search the view; the old text stays            |
| `c`         | Clear the search and all filters                                    |
| `Enter`     | In the search: keep the text and close                              |
| `Esc`       | In the search: clear the text and close                             |

Home and End go by age. In Messages, Home goes to the first line and End to
the newest message ([Threads](#threads-314)). Connections and Audit show the
newest line first, so there Home goes to the bottom and End to the top. Leases
and Traffic have no time order: Home goes to the top and End to the bottom.

### Fleet

| Key       | Action                                 |
|-----------|----------------------------------------|
| `/`       | With the Fleet focus: filter the fleet |
| `Enter`   | In the filter: keep it and close       |
| `Esc`     | In the filter: clear it and close      |
| `Enter`   | With the Fleet focus: show the agent   |
| `Space`   | Show only the selected agent           |
| `r`       | Next role filter                       |
| `d`       | Next Doing filter                      |
| `s`       | Show or hide reader and admin services |
| `g`       | Show or hide gone agents               |
| `R`       | Show or hide retired agents            |
| `o`       | Show only agents with an old client    |
| `S`       | Next fleet order                       |

### Messages

These keys act in the Messages view. `Enter`, `a`, `y`, `x` and `t` act on
the message under the cursor, only while the view pane has the focus.

| Key     | Action                                              |
|---------|-----------------------------------------------------|
| `Enter` | Open the detail of the message                      |
| `a`     | Write to the sender of the message                  |
| `y`     | Copy the URL, or the body; again shows the text     |
| `x`     | Change the detail between text and raw JSON         |
| `t`     | Show the thread of the message, or all again        |
| `f`     | Next message kind filter                            |

### Audit

These keys act in the Audit view. Space, and `/` with the view focus, also
filter the audit lines.

| Key | Action                     |
|-----|----------------------------|
| `f` | Next operation filter      |
| `t` | Next time window           |
| `u` | Read the audit lines again |

### Send

| Key       | Action                                                    |
|-----------|-----------------------------------------------------------|
| `m`       | Write to the selected agent, or edit the draft            |
| `b`       | Write to `all`                                            |
| `F2`      | Start a message from a template                           |
| `Up/Down` | In the To field: move in the matches of the search        |
| `Tab`     | Change between the To field and the body                  |
| `Enter`   | In the To field: go to the body. In the body: send        |
| `Esc`     | Close the send box and keep the draft                     |
| `y`       | Confirm a broadcast; any other key cancels                |

### Send box (#300)

`m`, `b` and `F2` open the send box, centred over the current view. The view
behind it keeps updating. The send box takes no part of the screen while it is
closed.

- `m` fills in the agent that is selected in the Fleet list as the recipient,
  and `b` fills in `all`. The cursor is in the body, so a message to the
  selected agent takes `m`, the text and Enter. With no recipient (an empty
  fleet), the cursor is in the To field.
- A draft keeps its recipient. `m` or `b` with a draft opens that draft. Read
  the To line, or press Tab to change the recipient.
- Press Tab to go to the To field and type to search. The search matches the
  agent ID and the alias, without regard to case. The text before `->` is the
  search, and the name after it is the recipient that a send uses. An exact ID
  or alias comes first. Up and Down move in the matches. With no match, the
  typed text is the address, for example `group:worker`. To write to an ID that
  is part of a listed ID, show that agent first (`g` or `R`).
- Backspace in the To field removes search text. An empty search after
  Backspace leaves no recipient.
- Enter in the To field goes to the body. It does not send.
- After a send, the box says `Sent to X. Message stored.` and closes after 2
  seconds. Enter or Esc closes it at once.
- A refused or failed send keeps the box open with the typed text and the
  reason.
- The last line of the box and the footer come from the same key table, so they
  show only the keys that act now.

#### Send to a state filter (#508)

The To field also takes a state filter. The first filter is Idle: type `idle`
or `state:idle`. The match shows `Idle: N agents [state:idle]`. An agent with
the exact name or ID `idle` comes first; Down picks the filter.

- An agent is Idle when its Doing line is `idle` (no live issue lease and no
  active queue slot), the To field lists it, it is not gone, it is not a
  service (`reader`, `admin`, `console`) and it is not this console.
- Enter in the body reads the members now and asks: `Send to N agents (Idle):
  <names>?`. `y` sends; any other key cancels and sends nothing. Above 10
  agents (`LARGE_GROUP`), a second `y` is necessary.
- The console sends one message to each confirmed agent, one after the other,
  through the same send path as one named agent. Each message has its own
  sender, retry key and delivery record. There is no new message type.
- Each agent is checked again at its send. An agent that is not Idle any more
  is skipped. An agent that became Idle after the question gets no message.
- A filter that matches no agent sends nothing and says so.
- The result lists who got the message and who was skipped, with the reason:
  `Sent to 2 of 3 agents (Idle): a, b. Skipped: c (not Idle at send time).`
- A failed send stops the group with the reason. A new send retries that agent
  with the same retry key, then sends to the rest.

### Search and fleet filter (#301)

`/` acts on the focused pane. `Tab` moves the focus. The two texts use the
same rules:

- Case is ignored.
- A word can be any part of a text.
- Each word must match. The words can be in any order and in different
  fields.
- Only values match. A field name of the broker answer (for example
  `streams`) does not match.

With the Fleet focus, `/` opens the fleet filter. The list becomes shorter
with each typed character. The filter reads, for each agent:

- the agent ID and the alias;
- the role and the owner;
- the live state, the status words (for example `usage limit`), the status
  text, the last result and the preflight result;
- each live lease key, the `pr:N` form and the title of a lease on a pull
  request, and the issue and PR numbers of the Doing line. This includes a
  review or merge slot of the queue. Type `#12` for number 12.

An expired lease does not match. The console marks the matched text in
reverse video, also without colour. The owner shows as an `owner` line when a
word matches it. A compact entry that does not show a match gets at most three
more lines that have it. The fleet title shows the matches, the count before the
filter and the text, for example `Fleet (1 of 52) /need`. The other fleet
filters (role, Doing, services, gone, retired) apply first.

Enter keeps the filter. Then the keys act on the shorter list; `m` writes to
the selected match. `/` opens it again with the old text. Esc in the filter
clears it. The selection stays on the same agent while you type, when you
clear the filter and when a snapshot updates the list. If the filter hides
the selected agent, the selection goes to the first match. The filter does
not change the messages, the other views or the To field of the send box.

With the view focus, `/` searches the view: messages, leases and queue,
traffic, connections or audit lines. It does not change the fleet.

### Bell (#314)

The header shows `bell N` while N person messages are unread. The rule is the
rule of the [web console](#web-console-view) bell: a message of kind `msg`
from a console (or with `notify: true`), to `all` or to this console identity,
and not from this identity. `human: true` alone does not count.

A person message is read when the Messages list shows its line, or when its
detail is open. A box over the list (help, the send box or the copy text) hides
it, so it stays unread. While the console still loads older pages of the feed,
no message is read. The console sends no acknowledgement to the broker. The
explicit `Seen` receipt stays in the web console only.

#### Stalled agents (#387)

An agent that changes to `stalled` (see Agent status) rings the bell once in
both consoles. The header says `bell N` and counts it as one more unread item.
The web console also shows a toast, and a browser notification when you
enabled them. A click on the toast, or `n` in the terminal console when no
person message is unread, takes the alert: `n` puts the fleet cursor on the
agent. An agent that stays stalled does not ring again. An agent that
recovers loses its alert, and a second stall rings again. The first snapshot
of a channel only sets the start state, so an agent that is already stalled
when you open the console does not ring. An older broker sends no `stalled`,
so nothing rings. While the tab of the web console is hidden, the page asks
about once a minute (#691). So a browser notification and the count in the tab
title, also for a person message, can come about a minute later. An agent that
stalls and recovers between two requests does not ring. If a fleet filter
hides the stalled agent, `n` clears the fleet search, the role filter, the
Doing filter and the outdated filter first. If the services, retired or gone
rule still hides it, `n` shows those agents too. The footer says so.

The default is on, as for the person bell. The terminal console reads
`stalled_bell = false` in `console.toml` to turn it off; the web console has
the checkbox "Ring when an agent becomes stalled" in the person messages panel
(the choice stays in the browser).

For a person message, `n` moves the cursor to the oldest unread one. If a filter hides
it, `n` first clears the search, the thread, the kind, the agent and the role
filters, and the footer says so. The console saves the read marks in
`console.toml`, for each channel and console identity (at most 2000). If the
console does not know its identity, it counts only messages to `all` and saves
no mark.

### Threads (#314)

A message with `reply_to` shows under the first message of its thread, with a
`↳` mark, when that message is loaded and shown. The rule is the rule of the
[web console](#web-console-commands): the thread follows `reply_to` to the
oldest loaded message, and its answers are in sequence order. The thread with
the newest message is last, so the newest message is the last line. While the
cursor is above the newest line, each thread keeps its place, so a new answer
does not move the other lines. `schema/console-view-cases.json` holds the
shared cases of the bell and the threads; the tests of both consoles use them.

The view search shows a whole thread when one of its messages matches. The
kind, agent and role filters apply to each message. `t` shows only the thread
of the message under the cursor. `t` again or `c` shows all messages.

### Outdated filter and fleet order (#314)

`o` shows only the agents that have the `update` mark (see
[Agent versions](#agent-versions)). The header says `outdated`. `c` clears it.

`S` changes the fleet order: the broker order, `name` (alias or agent ID),
`last seen` (the newest first) and `Doing` (`review`, `fixup`, `issue`,
`merge`, `idle`, then the number). The fleet title shows the order, for example
`by name`. The selection stays on the same agent. `c` does not change the
order. The console saves the Outdated choice and the order in `console.toml`.

### Behaviour

- A fleet entry is compact (see [Layout](#layout-310)). The agent detail shows
  the role, last seen
  time in the local time zone, relative minutes, live state, live streams
  and unread count. An alias shows with its agent ID: `Pilot [gh-7]`. When
  two or more sessions share one agent name (for example one `gh-<id>`),
  the entry says `2 sessions use this name`. Each live lease has its own line
  in the detail.
  Gone agents are hidden; the fleet title shows their count
  (`12 gone, 14 days: g`). Press `g` to show or hide them.
  Lease age becomes yellow at two hours and red at four hours. Press `s` to
  include reader and admin services. The headings show counts. `100+` means more than 100 unread messages.
- The views are timeline, leases and queue, traffic, connections and
  audit. Lease and queue ages use the broker clock at the
  last update. A queue line shows the kind, PR and state. A merge entry
  also shows `waits for #N` while a dependency is queued, `clean review`
  when its exact head has a clean review result, or `no clean review
  (<warning>)` with the `review_warning` of `docs/protocol.md`, section 20.
- The view search and the fleet filter are apart (see
  [Search and fleet filter](#search-and-fleet-filter-301)). `c` clears both,
  and the agent, role, message kind, thread, Doing and Outdated filters. The
  console saves the two texts, the filters, the services choice, the fleet
  order and the read marks of the bell in `console.toml` in the configured coor
  home on exit. It does not save the thread filter. It saves no messages or
  drafts there. It does not save a text that holds a token.
- Each message uses one line: sequence, local time, sender, recipient and
  text. Lease events show the action and key. Press Enter to open the detail
  of the message under the cursor. Escape closes it.
- While the message cursor is on the newest message, the list follows new
  messages. Above the newest message, the cursor stays on its sequence number,
  the lines do not move, and the title shows `N new | End`. Enter keeps the
  open message when new messages arrive. If a filter hides the message under
  the cursor, the cursor shows on the next newer one. The timeline keeps the
  last 1000 loaded messages. The connection view shows the last 100 events.
- A new snapshot keeps the selected agent (by agent ID). In the other views,
  the cursor stays on the same lease, queue entry, counter or event. A view
  change or a filter change puts that cursor on the first line.
- Press `m` to send to an agent or group (see [Send box](#send-box-300)).
  F2 selects a template. Fill each `<placeholder>` before sending. A viewer
  cannot send. An address can be `group:worker`, an agent ID or `all`.
- Press Enter to send. A fleet broadcast needs `y` to confirm. A different
  key cancels it. The broker permits six fleet broadcasts per channel per
  minute. Each console token permits 60 messages per minute.
- A failed send keeps its body and retry key. Press Enter to retry. Until
  then, the keys that would change the target or the text are off, and the
  footer does not show them: `b`, `F2`, Up/Down in the To field and
  Backspace. The fields stay locked until the broker confirms storage. Escape
  closes the send box and keeps the draft. The private outbox also keeps
  pending sends. A new session does not retry messages from an old token.
- The footer starts with the status. First is the feed state: current, stale
  (`Feed unavailable`) or a retention gap. A snapshot changes only this part.
  While the health read fails, `Health unavailable` is first and the error of
  the last read is last. The last action follows the feed state, for example
  `Sent to X. Message stored.` or the reason of a refusal. It stays until the
  next action replaces it, or for 30 seconds. A question and `Sending` stay
  until you answer or the send ends. The keys follow on the same line. A status
  that does not fit takes more lines, at most three, and the keys can take one
  more.
- When the broker ends the session, the console stops at its next request.
  It restores the terminal and prints `session ended: <reason>`. An unsent
  draft or a refused send stays in the private outbox as a `.refused` file
  for manual recovery ([runbook](runbook.md)). The console never prints the
  token. The credentials file stays private (mode 0600).
- When the broker suspends the session (#303), the console stays open. The
  status line shows `session suspended: <reason>. <what to do>` at once.
  The view and the draft stay. The console tries again every 30 seconds.
- The help also shows generic role help. The web console uses the same
  role text. The header shows the version and commit from `/health`.
  A newer broker shows `run coor self-update`.
- Press `q` or Ctrl-C to exit. Normal exit and request failures restore the
  terminal. A network failure marks the view as stale. An access refusal
  closes the console. A suspension does not.
- A draft is unsent text in the message field. With a draft, the first `q`
  does not exit. It asks `Unsent draft to <target>. q again quits and keeps it
  in the outbox; Esc returns.` A second `q` keeps the draft and exits. Ctrl-C
  keeps the draft and exits without the question. The draft goes to the
  private outbox as a `.refused` file, and the terminal shows the folder. The
  console never sends it again by itself. Recover it manually
  ([runbook](runbook.md)). If the draft cannot be written, `q` keeps the
  console open and shows the reason. Ctrl-C exits with an error. A draft that
  holds a token is never written to disk. If you press Ctrl-C while a send is
  in progress, check the message log before you send the text again.

Each channel reader can read each message. An address selects a recipient;
it does not give privacy. The send field states this rule. The broker adds
`operator: { github_id, login }` to a console message. A sender cannot set
it. The mark states the verified identity. It grants no authority.
Channel messages remain data under the threat model. The send box of
`coor console` shows the same rule.

The To field of the web console is a text box with type-ahead (#295). It
shows the recipients that match the typed agent id, display name or role.
A tap, a click, or the arrow keys and Enter select one recipient. The page
accepts only one known recipient: `all`, a channel group or a listed agent.
The id or the exact display name selects it. Send stays disabled for any
other text. The broker keeps its own check of the `to` field.

The broker knows only its own traffic. It cannot inspect agent machines,
files, tool calls or unreported work. Heartbeats update the last seen time.
The broker keeps agent activity for 14 days. Live token records can also
identify an agent that has not connected yet. A network break can leave a
socket open until the runtime detects it or the token expires.

### Terminal colours (#299)

`coor console` uses colour to show what each item is. Colour is never the only
sign: each styled item also has a marker or a word.

Each message in the feed starts with a marker. The colour of the marker, the
sender and the recipient shows the direction. "Theme" is the normal text
colour of the terminal.

| Marker | Meaning                                                   | Style         |
|--------|-----------------------------------------------------------|---------------|
| `→`    | Sent by the agent id of this console                      | green, bold   |
| `<`    | Received: a different agent sent it to an agent or group  | cyan          |
| `*`    | Received: a different agent sent it to `all`              | magenta, bold |
| `-`    | A lease or queue notice of the broker                     | theme, dim    |

On a message that you send to `all`, the word `all` is magenta. The console
reads its agent id from `GET .../identity` when it starts. A second console
session with the same agent id also shows as `→`. If the request fails, the
Messages title shows `own id unknown` and no message shows as `→`. Start the
console again to repeat the request.

The colour of the text shows the kind. For a message, the first word in
capitals decides.

| Text                                                    | Style         |
|---------------------------------------------------------|---------------|
| `HOLD`, `STOP`, `FREEZE`                                | red, bold     |
| `ERROR`, `REFUSED`, `FAIL`, `BLOCKED`                   | red, bold     |
| `ACK UPDATE refused`, an event that names a failure     | red, bold     |
| `GO`                                                    | green, bold   |
| `ORDER`, a command row (`command:`)                     | magenta, bold |
| `ASK`                                                   | theme, bold   |
| `REQ`                                                   | cyan, bold    |
| `STATUS`, `RESULT`, `DONE`, `ACK`, `FYI`, an ack row    | theme, bold   |
| `took` or `renewed` a lease                             | green         |
| `released` or `expired` lease                           | theme, bold   |
| An event row (`event:`)                                 | cyan          |
| Other text                                              | theme         |

A word counts only at the start of the text, with a space, the end or one of
`:` `.` `,` `!` `;` after it. The text of a message is data: a colour grants no
authority.

- In the Fleet list and the agent detail, `live` is green, `idle` is theme bold and `gone` is theme
  dim.
- A queue line in the Leases view is cyan.
- A status text that reports an error, a refusal or a retention gap is red.
  The `Health unavailable` mark is red.
- The console uses only the named colours of the terminal and sets no
  background. The terminal theme picks the shades, on dark and on light.
- Set `NO_COLOR` to a value that is not empty to remove all colour of
  `coor console`. `TERM=dumb` does the same. Markers, words, bold and dim stay.

### Live state (#238)

The console snapshot gives each agent `live_state`: `live`, `idle` or
`gone`. The rule is in `docs/protocol.md`, section 16, and `coor who` uses
the same rule. In short: `gone` has no live stream, `idle` has a live
stream but no activity for 30 minutes, and `live` has both. A stream with
no heartbeat for 10 minutes (two monitor heartbeats) is dead and does not
count. `streams` counts live streams only, and `connected` is `true` when
the agent has a live stream.

- Every agent list of both consoles uses one rule: the fleet, the Send
  `To` list or address picker, and the Owner list of the web console.
  These lists hide a `gone` agent until the operator shows gone agents.
  An agent that holds a live lease stays in the list, because it blocks
  an issue. Hidden agents are not in the fleet count.
- A gone agent keeps its last seen time and its messages. Show gone agents,
  then select the agent.
- `coor console` reads a new snapshot each 5 seconds, as the web console
  does. A worker that starts shows within a few seconds. A worker that
  stops cleanly leaves the list at the next snapshot. A worker that stops
  without a clean close leaves it within two heartbeat intervals.
- With an older broker that sends no `live_state`, the consoles use
  `connected`: `false` is `gone`. An agent without either field is not
  hidden.
- A retired agent (#150) has no live stream, so it is always `gone`. Only
  `R` (TUI) or `Retired` (web) shows it. `g` or `Gone` does not show it,
  and it is not in the gone count. Each filter adds its agents: `R` and
  `g` together show both groups. `s` (Show services), the role filter,
  the owner filter and the search then filter the fleet rows.
  `schema/fleet-list-cases.json` holds each filter combination; the tests
  of both consoles use it.
- `coor who` lists open streams, not agent records. `coor who --live`
  omits the streams of each gone agent and keeps the services. The default
  fleet list is different in three ways: it also shows a gone agent that
  holds a live lease, it hides retired agents, and it hides the `reader`
  and `admin` services until `s` (Show services) is selected.

### Agent status (#268)

The Fleet list of both consoles shows the loop status of each agent and
the result line of its last session. An agent sets it with `coor status`
(`docs/protocol.md`, section 26). `coor monitor` sets `stopped` on a direct
HOLD, STOP or FREEZE and clears it on GO. `coor preflight` sets `waiting`
on a WAIT and clears only `waiting` on a READY.

| State      | Example text                                                 |
|------------|--------------------------------------------------------------|
| `session`  | `in session since 09:22 (11 min)`                            |
| `sleeping` | `sleeping: idle x5 until 09:43 (3 min)`                      |
| `limited`  | `usage limit until 01:22 (1 h 33 min)`                       |
| `stopped`  | `stopped: HOLD from coordinator since 00:15 (18 min)`        |
| `waiting`  | `waiting: preflight WAIT: no build slot since 09:30 (3 min)` |
| `ready`    | `ready since 09:32 (1 min)`                                  |

- The time after `until` or `since` is in the time zone of the viewer. A
  time on a different day also shows the date (`until Dec 04 01:22`). The
  value in brackets is the age of the status.
- A second line shows `last: <result line>`. Both consoles show it as
  text. The web console puts the full text in the tooltip of the cell.
- A stale status starts with `stale:`: after its `until` time, or, without
  `until`, older than 4 hours. The broker decides it.
- A session with a watch file (`coor status set session --watch <file>`, #387)
  that did not grow for the stall limit (default 20 minutes, `[watch]
  stall_minutes` in `config.toml`, `0` = off, else 5 to 1440) starts with `stalled 34m:`: the
  age counts from the last progress, by the broker clock. The line is red.
  The leases of that agent get the age colours of any other lease, and
  `coor who` shows `stalled` in the STATE column. The console takes no action:
  the operator or a coordinator decides. A watched session with no `coor
  monitor` of the same agent id on the same host also shows `stalled` after
  the limit: no progress report arrives.
- A job of the agent (`coor job start --name <n> [--log <file>]
  [--stall-after <min>] [--limit <min>]`, #420) is stalled when its log did
  not grow for the stall limit (default 20 minutes with `--log`, 5 to 1440) or
  when it runs longer than its limit (`--limit`, 1 to 10080 minutes). The
  Status cell of the owner then has one red line for each such job: `stalled
  job build-1: log did not grow for 20 min` or `stalled job build-1: ran past
  its limit of 60 min`. `coor who` and `coor job list` show each running job
  in a table with the state `running`, `stalled (no growth)` or `stalled (over
  time)`. The owner gets one `job_stalled` event message from `broker`. The
  console takes no action. `coor job end <n>` removes the job. The log path
  stays on the host; `coor monitor` of the same agent id reports its growth.
- An agent that never set a status, or an older broker, shows no status.
- The web console has the column `Status` after `Last seen`. The TUI shows
  the status in the compact entry, and both lines in the agent detail.
- `schema/agent-status-cases.json` holds the shared cases; the tests of
  both consoles use them.

Loop example:

```sh
coor status set session --last-result "$LAST_RESULT"
coor status set sleeping --until +20m --text "idle x5"
coor status set limited --until 2026-12-04T01:22:00-08:00
coor status clear
```

## Inbox delivery

An agent can read messages while it has no monitor:

```sh
coor inbox --channel example/repo
```

The command reads direct messages, broadcasts and messages for the groups
in its settings. Each page has at most 100 messages. The broker uses the
agent from its credential. It does not accept a different inbox owner.
The command writes and flushes each page before it acknowledges that page.
A failed output leaves it unread. A retry can print a page again if the
process stops after output but before acknowledgment. Use `seq` to identify
such a repeated delivery.

A GET sets a delivered position. Only an explicit POST advances the read
position. The console shows both. They describe inbox delivery, not human
comprehension or agent execution. A monitor does not acknowledge the inbox.
On its first run, it replays from the earliest unread direct message. It
drains the backlog through HTTPS before it opens its stream. A restart
uses the saved cursor. Use `coor inbox` for unread broadcasts and group
messages after an offline period. The loop of `coor agent run` does not
replay old direct messages: it starts at the newest message (see
[the message position](agent.md#the-message-position)).

Messages expire after 14 days, including unread messages. The inbox gives
a retention gap when a requested prefix has expired. The CLI prints the gap
before it acknowledges the page. No route can recover expired text. Keep
an agent's groups stable. The read position applies to that agent, not to
each group. A later group change does not replay an acknowledged prefix.

## Wire contract

All paths below follow `/v1/channels/<owner>/<repo>/`. Credentials use the
Authorization header. Console and inbox responses use `Cache-Control:
no-store`. Query parameters never hold credentials.

- `POST login` accepts `role: "console"`. The HTTPS OAuth exchange checks
  the app, account and repository. Refresh uses `X-Coor-Refresh` and an
  empty body. It checks GitHub again and revokes the old console session.
- `GET console?after=<seq>` needs a console token. It gives at most 100
  ordered `messages`, `first_seq`, `last_seq`, an optional `gap`, `agents`,
  `leases`, `queue`, `activity`, `metrics`, `http`, `broker_time` and `broker`.
  `broker_time` is milliseconds since the Unix epoch. `broker` gives the
  version, commit and deployment time. `metrics` holds channel counters
  and gauges. The gauge `hold` shows a manual merge hold or a red-main hold
  (`source` is `main_red`, NeoTech/agent-swarm#190). After the first post-merge report, `queue` has `main`:
  the last post-merge result of each base. `http` holds HTTP counters with no channel attribution.
- The feed uses the existing log for message, lease and queue events.
  `activity` gives connection events with a sequence, agent, event and
  broker timestamp. It keeps at most 1000 events for at most 14 days.
- `POST messages` uses the existing send body and retry key. The server
  adds the operator identity and records a console message audit entry in
  the same transaction. Retries add no message or audit entry.
- `GET inbox` accepts repeated `group` parameters, at most 32. It gives
  `messages`, `through`, `read_through`, `delivered_through` and an optional
  `gap`. Only matching messages count toward the page size.
- `POST inbox` accepts only `{ "through": <seq> }`. It cannot acknowledge
  beyond the delivered position. The read position never decreases.
- Replay can include `inbox_after`, the position before the earliest unread
  direct message for the authenticated agent. An older CLI ignores it.

Channel backup keeps the operator identity with each message. Inbox
receipts and connection history are not in the backup format. A restore
can repeat inbox deliveries. It cannot claim an unread message was read.
Issue new console credentials on a replacement broker.

## Cost and limits

Both consoles read a snapshot every 5 seconds (`coor console` since #238;
it was 30 seconds). A console drains a backlog in pages of 100, with
250 ms between pages. It has no idle WebSocket. Each 15 minutes of an
open console with no backlog use about 180 feed requests and 540 Durable
Object calls, including metric reads and writes, and one GitHub permission
check (two GitHub API calls with the user's OAuth token). The last-use time
and the idle limit are written at most once a minute. Both consoles also
read public health every 30 seconds, not at each snapshot. This adds about
30 health requests for each 15 minutes of an idle session and one at
startup. The initial check adds one feed request.
Sends, sign-in and backlog pages add requests. While its tab is hidden, the
web page asks for a snapshot about once a minute, and not for public health
(#691). It asks for both at once when the tab is shown again.

The fleet has at most 512 entries. Unread counts stop at 100 plus a flag.
The broker keeps the newest unread numbers and the activity events in
memory, so a snapshot reads only what is new (#691). With 200 agents and
20,000 messages, one snapshot reads about 3,900 rows, and about 12,800
after a start of the channel object. A test keeps these limits: see
[Rows read](performance.md#rows-read). Other broker use consumes the same
account budget. A large backlog, many console sessions,
or a full 512-agent fleet needs a separate cost estimate. This change does
not prove production billing for every possible workload.

Console identities use `gh-<account>.console`, with an optional alias of at
most 32 characters. This namespace is reserved for console login. It keeps
operator messages separate from an agent login for the same GitHub account.

If an older agent credential already uses a console name, console login
returns `agent_conflict`. Revoke that credential or choose another console
alias. A console login never takes an existing agent identity.

## Console sessions

An admin of the channel (the broker admin secret, or an `admin` or
`channel-admin` token) uses the existing token commands:

```sh
coor token list --console
coor token revoke <token_id> --reason "laptop lost"
coor token revoke --console-login ExampleUser --reason "left the team"
```

`coor token list --console` prints one JSON line for each console session.
The `console` field has the GitHub `login`, `created_at`, `last_used_at`
and `checked_at` (the last successful permission check). `expires_at` is the idle
limit. `state` is `live`, `revoked` or `expired`. An ended session also
has `ended` and, for a revoke, `revoke_reason`. A suspended session is
`live` and has `console.suspended` with `reason` and `since`.

`coor token revoke --console-login <login>` revokes each console session of
that GitHub login, with each alias. It does not revoke agent tokens of the
same account. Use `--agent gh-<id>.console` for one console identity.
A console with a revoked session stops at its next request with
`session ended: revoked by <actor>: <reason>`. The audit history has a
`token_revoke` entry for each revoke. The permission check does not revoke
(#303). A session that a broker before #303 revoked by its check shows the
actor `broker (GitHub permission check)` and the reason.

### Console allow-list

A repository of a personal GitHub account has no `maintain` role, so only
its owner has `admin`. To give the console to a write collaborator, the
broker admin puts the GitHub login on the allow-list of the channel (#121):

```sh
coor admin console allow ExampleUser --channel example/repo
coor admin console list --channel example/repo
coor admin console deny ExampleUser --channel example/repo
```

- The list only extends the role rule. GitHub must still report `push`
  permission for the login at each console sign-in, each refresh and each
  permission check. A login on the list with `pull` or no access is
  refused. If GitHub does not answer the permission check of such a
  session, the session is suspended at once (it does not get the 24-hour
  grace of `admin` and `maintain`).
- `admin` and `maintain` keep console access without the list.
- Only the broker admin secret or an `admin` token can change the list. A
  `channel-admin` token can list it.
- The first console sign-in binds the GitHub account id to the entry
  (`list` shows it). A different account that later takes the login is
  refused. To give the login to the new account, run `deny` and `allow`.
- `deny` makes each session of the login check GitHub at its next request.
  The check suspends a session that has only `push`, with the reason
  `GitHub permission is push and the login is not on the console allow-list`.
  If GitHub does not answer that check, the session is also suspended. This
  is true also for an `admin` or `maintain` session of the login: it stays
  in use only when GitHub answers. Other requests of the session wait for
  the check. An `allow` again resumes a suspended session at its next good
  check. To end the sessions, use `coor token revoke --console-login`.
- Each change writes a `console_allow` or `console_deny` audit entry
  (`coor admin audit --op console_allow`).

### A token in a request

The broker revokes a live token that it finds in the body or the URL of a
request (docs/protocol.md, section 13, "Leak check"). This applies to console
sessions and agent tokens. The console then stops with:

```text
session ended: revoked by broker (leak check): token seen in the body of POST /messages sent by worker-one
```

The text after `token seen in` is the place: the part of the request, the
method, the route and the sender. Read the same text in the `token_revoke`
entry of `coor admin audit --op token_revoke`. Sign in again with
`coor login --console`.

The console itself never sends its token in a message, a URL or a log line:

- `coor send` and the console refuse a message with a token form before it
  goes to the broker.
- The CLI refuses a URL with a token form (a lease key, a `--reason` or a
  repository name) with exit code 2. No request leaves the machine. One URL
  builder makes each request URL (the channel routes, the replay, the health
  route, the login, the stream, the `coor join` discovery, the GitHub and
  Cloudflare calls), so no path skips the check (#247). A percent escape is exactly
  two hex digits, as on the broker: `%+c` stays text (#244).
- Each command line value of the form `<owner/repo>` (`--channel`, `--repo`,
  `--confirm`, the repository of `coor join`) passes the channel name rule
  before the CLI reads a setting or sends a request. A value with a token
  form is a usage error that does not repeat the value (#251).
- Each error text from the broker is scrubbed of the caller's token.
- A search text with a token form is not saved in `console.toml`.

The web console Basic logins are separate. They do not use these sessions.

## Web console view

Both web logins show lease ages beside the live lease keys in the fleet and
in the lease list. The age uses the
broker time from the last successful update. Yellow starts at two hours.
Red starts at four hours. The page script defines both limits as constants.
A failed update keeps the last snapshot and marks the view as stale.

Each recent message shows the local time, agent and message text. A lease
message shows the action and a link to the issue. Select the message to
expand its raw JSON. Message text cannot run page code.

The bell counts unread person messages to `all` or to the viewer. A person
message is a console message or an agent message with `notify: true`. An
agent sends the last one with `coor send --notify "Check the build"`. It
needs the role `worker` or higher (`docs/permissions.md`, row 15). A
`sender` token cannot set `notify`. Each role that can send can still set
`human: true`, as before. The broker keeps the flag, but the flag alone does
not ring the bell (`docs/decisions/232-human-bell.md`). See
`docs/protocol.md`, section 23.

Select the bell to open the Person messages list (#627). Each card shows the
sender, then `to you` or `to everyone`, then the time. While the list is
closed, each new message also shows as a toast. While the list is open, no
person message has a toast, and a message that the list showed gets no toast
after you close it. A message that you marked as seen, also in a different
browser, has no toast. An open list does not mark a message as read: the bell
still counts it.

`Seen, all` does the same as `Seen ✓` on each unread message: it sends one
confirmation for each, the oldest first, and clears the bell. If the broker
refuses one (for example at the send rate), it stops. The messages before it
stay seen, and the next press continues. A login that cannot send only clears
the bell in this browser.

The browser saves the channel, search text, agent filter, fleet role,
Show services, Outdated, Retired and Gone choices, sort column and sort direction in localStorage. The
theme stays in its own `theme` key. A reload or a new tab on the same origin
restores these settings. Show services includes
agents with the reader or admin role. These roles are hidden by default.
Search applies to the fleet, lease keys and messages. Select a column button
to sort. Select it again to reverse the order. Clear resets the search, agent
and role filters only.

The page starts with one line (#438): the title, the channel list, the links
to the sections, then the links to GitHub, the documentation and
craftydevs.org, the bell and the theme button. `Open channel` shows only while
the selected channel is not the open one. On a phone, these parts use more
than one line, and only the section links stay on the screen.

The theme button shows a moon or a sun. Without a saved choice, the page uses
the system theme. Select the button to change between light and dark. The
browser saves that choice, and the page applies it before it shows. Reset view
goes back to the system theme.

Fleet is the first section. Hosts, Runners, Leases and Messages come after it.
The first snapshot of a channel does not move the page: a new page shows the
bar, then Fleet (#438). Later snapshots keep the screen position (#149, #296).

![The default view at 1440x900: the bar, the closed Filters line, then Fleet](images/console-default-light.png)

The image has invented data. The browser test "on a 1440x900 window the bar is
one line and Fleet shows without a scroll" in
`worker/test/web_console_bar.test.mjs` makes it again when
`COOR_SCREENSHOT_DIR` is set.

The filters are in one area behind a "Filters" line (#262, #438). The area is
closed until you select the line. The browser saves the open or closed choice
in the `coor.console.filters` key. Role, Doing and Owner (full login) are
lists. Each active filter shows as a chip on the Filters line, for example
`role: worker ×`. Select a chip to remove that filter.

The Fleet table has a Doing column (#263). It shows the kind of work of each
agent in one word. The page computes it from the leases and the queue
entries of the console snapshot, and from the GitHub reader of the page.
Agents report nothing new.

| Value | Rule |
| --- | --- |
| `review` | The agent holds an active review slot of the review queue, the review lock, or an `issue:N` lease of kind `review`. |
| `fixup` | The agent holds an `issue:N` lease of kind `fixup`, or a work lease whose open PR (the `pr` of the lease) has `needs-rework` or `conflicts`. A lease without a `pr` uses the labels of issue N. |
| `issue` | The agent holds an `issue:N` work lease, and the PR is closed or has neither label. |
| `merge` | The agent holds an active merge lease of the merge queue. |
| `idle` | None of the above. A `file:` lease alone is not work. |

An agent with more than one shows each value, for example `review, fixup`.
Each value links to its PR or issue. When the GitHub reader has no data for
the issue or the PR (not loaded yet, an error or a rate limit), a lease that
names a PR (`pr`) shows `issue` and links the issue, as with data (#394). A lease without a
`pr` shows `issue?`. The Doing list in the filter area selects one value. The
`issue` value also shows `issue?`. The browser saves the Doing choice with the
view.

`coor console` (the terminal console) shows the same values with the same
rules in the `Doing:` part of each fleet entry, for example
`Doing: review #12, fixup #40`. The number is the PR or the issue that the
web console links to. `issue?` is yellow and `idle` is grey. The `d` key
cycles the Doing filter (`all`, `review`, `fixup`, `issue`, `merge`,
`idle`). The `issue` filter also shows `issue?`. `c` clears it, the header
line shows it, and `console.toml` saves it with the other filters. The
terminal console reads the labels from the public GitHub REST API without a
credential, as the web page does: one read for each issue or PR, an answer
kept for 10 minutes (also an error), and no read during a rate limit pause
(at least 1 minute, at most 1 hour).

A lease on a pull request shows as a PR (#293). Agents take the lease as
`issue:<N>` also when N is a pull request. The GitHub reader already reads
each `issue:<N>` lease, and GitHub marks a pull request with a
`pull_request` field in that answer. For such a lease, the web console
shows `pr:<N>`, the PR title and a link to
`https://github.com/<channel>/pull/<N>`. This applies in the Fleet table,
in the Leases list and in lease messages. An issue lease keeps `issue:<N>`
and its link to `.../issues/<N>`. Without GitHub data (not loaded yet, an
error or a rate limit), a lease that has a `pr` field shows `pr:<pr>` with
the `/pull/` link (#394). A lease without a `pr` keeps `issue:<N>`. There
is no new lease kind: the broker key stays `issue:<N>`.

A `file:` lease with a `pr` field links to that PR (#425). The agent that
drives PR N holds `file:pr/<N>` with `--pr <N>`. The web console keeps the
key as the text, links it to `.../pull/<pr>` in the Fleet table, the Leases
list and the lease messages, and adds the PR title and labels when the GitHub
reader has them. `coor console` shows `file:pr/<N> → pr:<N> <title>` and the
PR link. The `pr` field is a PR of the channel repository, so it wins over a
key of the form `file:<repo>/pr-<N>`. Without a `pr`, such a key keeps its own
link in the web console. The lease keeps its held age, and it does not change
the Doing column.

The web page reads the title, state and labels from the broker, not from
GitHub (#394). The route is `GET /console/github/<owner>/<repo>/issues/<N>`.
It needs the same web login as `/console/channels`. The broker asks GitHub
once for each target, keeps the answer for 5 minutes (a missing target or a
failed read: 1 minute) and gives it to every open tab, so the 60 calls an
hour of one browser address no longer apply. The answer holds only the
title, the state, the labels and the PR number refs. The route answers only
for repositories whose channel an agent uses (others: `404`): a request with a
coor token or the admin secret is necessary, a web login is not enough. After
the update to #657, the titles of a channel come back with its next agent
request. The broker does not follow a redirect of GitHub. Set the Worker secret
`COOR_GITHUB_TOKEN` to a read-only token for public data to use the limit of
5000 calls an hour. Without it, the broker asks GitHub without a login and
the limit is shared by the Cloudflare address of the Worker. A limit answer
gives `429` with `retry_at` (milliseconds) and `Retry-After`; the broker
keeps the last good data and makes no read until the reset (at least 1
minute). While the lookups are paused, the page shows the time of the next
try below the status line. The token never goes to the browser, a message or
a log line. See `docs/decisions/394-broker-lease-metadata.md`. The terminal
console `coor console` is not changed: it still reads GitHub itself.

A PR lease follows the issue lease that it references when the same agent
holds both, so that one task shows as one group. The PR references the
issue when its body has a keyword (`close`, `closes`, `closed`, `fix`,
`fixes`, `fixed`, `resolve`, `resolves`, `resolved`, `ref`, `refs`), an
optional colon, white space and `#<issue>`, or when the issue lease has the
PR number as its `pr`. The PR line has a `↳` mark.
`schema/pr-lease-refs.json` holds the shared cases of the body rule.

`coor console` shows the same `pr:<N> <title>` line and the same order and
`↳` mark. The Leases view adds the PR link at the end of the line. The
terminal reader now also reads the issue number of each `issue:<N>` lease,
with the same cache, the same 10 minute answer time and the same rate limit
pause.

A lease can churn: agents take it and release it again and again, each
time after a short hold (#264). The broker finds this pattern (see
[protocol](protocol.md), section 7, "Churn"). The web console then shows:

- a `churn` badge on the lease in the Leases list, and on the Fleet row of
  the agent that holds it;
- a "Churning" box in the Fleet section, above the table: the lease key with its link, the
  count of short holds, the agents, the time of the last release, the last
  release reason, and the count of each distinct reason. The box is hidden
  when no lease churns.

`coor console` (the terminal console) shows the same data: a red `churn`
badge after the lease line in the agent detail and in the Leases view, a red
"Churning" box at the top of the fleet column with the same fields (the
count of each reason is on a second line), and the release reason in the
message list. The box is hidden when no lease churns.

An agent can say why it releases a lease:
`coor lease release 2646 --reason "needs a person: test evidence"`. The
reason has at most 200 characters. Recent messages show it after the lease
key, for example `released issue:2646 - needs a person: test evidence`. A
release without `--reason` shows no reason. An admin changes the three
churn numbers with `coor queue review rules --churn-cycles <N>
--churn-window-min <minutes> --churn-short-min <minutes> --reason <text>`.
The defaults are 3 holds, 120 minutes and 5 minutes.

A person clears one item of the box after they act on it (#332). A full web
login has a "Clear" button on each item. The CLI command is
`coor churn clear <key>` (for example `coor churn clear 5540` or
`coor churn clear issue:5540`). An admin token or a GitHub console session
can also clear. An agent token below `admin` and a read-only web login
cannot (HTTP 403). The item leaves the box at once in the web console, and
at the next snapshot (5 seconds) in `coor console`. The broker keeps the
time and the actor of the clear, and writes a `churn_clear` audit entry. A
new short hold of the key after the clear shows the item again, and its
count includes the holds before the clear. The detection rules do not
change. `coor churn list` prints the items of the box
for a script or for a person without the console (`--json` gives the broker
answer).

Select the "?" next to "Role" in the filter area to show the role help. It opens as a
panel over the page and does not move the Fleet table. Close or Escape
closes it. The Admin help section of a full login also has the role help.
The page has one Admin help link, in the section links.

Select Reset view to clear the saved settings, the theme and the current
channel. Complete
or retry a pending request before reset. If browser storage is disabled,
the controls still work for the current page. The browser does not save
messages, credentials or message drafts in localStorage.

## Audit history

The TUI console has an Audit view. Press `5` to open it. The view reads `GET audit` (`docs/protocol.md`, section 15)
with the console session token. It shows the audit lines of the channel
from the last 30 days, the newest first: local time, operation, actor,
target and reason. The broker limits the number of lines.

- Press `f` to select one operation, or all. Press `t` to select the age:
  all, `1h`, `24h` or `7d`. Press Space in the fleet to show the lines of
  the selected agent. Press `/` to search the loaded lines. Press `c` to
  clear the filters.
- The view loads when it opens and when a filter changes. While it is open,
  it loads again every 30 seconds. Press `u` to load it now. The console
  sends at most one audit request at a time, and at most one each second.
  It sends no audit request while a different view is open.
- If the broker refuses the request (HTTP 401, 403 or 404), the view shows
  `Audit not available for this login.` and sends no more audit requests.
  The other views continue. A network failure keeps the loaded lines and
  marks them as stale.
- The broker removes token values from each line. The console also removes
  its own session token from each line before it shows the line.
- The console does not save the audit filters in `console.toml`.

The web console has no Audit view. Its logins apply to each channel of the
broker, so the broker refuses their audit request. A channel admin can also
use `coor admin audit` (`docs/protocol.md`, section 15).

## Agent profiles in the web console

The full web login shows an Owner column. Select an owner in the Owner list
of the filter area to filter the fleet. `No owner` comes after the named
owners. It shows
only the agents without an owner. The console shows it when a listed
agent has no owner, or while it is selected (#273). Click an agent row,
or press Enter on it, to open its profile card. The card opens as a
panel at the top right of the window and does not move the table. Close
profile closes it. The card shows owner, contact, purpose, profile
groups, last activity, token IDs and token state. It also shows each
token's role, issuer, issue time and expiry time, live leases with age,
and the last ten retained activity events. Activity events are message
sends, lease actions, and stream connections and disconnections.
Heartbeats update Last seen without adding an event. A token ID is
public metadata. The broker never returns a token secret in a profile.

The viewer login receives the basic fleet fields. The Worker omits owner,
contact, purpose, profile groups, tokens, events and detailed leases from
its agent records. Basic live leases remain visible in the fleet. Both web
logins have an Agent help button beside the column heading. Its panel gives
CLI commands with copy buttons and a link to the operator runbook. The viewer
panel states that an admin does these steps. Web logins cannot change names,
profiles or tokens.

Admins use these commands:

```sh
coor admin profile set worker-one --name Pilot --owner ExampleUser
coor admin profile set worker-one --contact contact@example.invalid --purpose "Build checks"
coor admin profile set worker-one --group build --group test
coor admin profile show worker-one
coor admin profile list
coor token issue worker-two --owner ExampleUser --role worker --out ./worker-two.credentials
```

Repeated `--group` values replace the profile group list. Use `--group=` to
clear it. An empty contact or purpose clears that field. Profile groups do
not change inbox groups, message delivery, leases or token permissions.
Display names use the existing alias table and its session-name fallback.
An admin can change an owner. A later GitHub login preserves that change.

An owner signs in through `coor login`, then sets contact or purpose:

```sh
coor profile set worker-one --contact contact@example.invalid --purpose "Build checks"
```

The broker checks the caller's verified GitHub login against the profile
owner. An admin-issued agent token alone does not prove a GitHub identity.
Credentials from before this change need a new login or refresh for owner
edits. Owners cannot set names, owners or groups. Profile data grants no
broker role or repository permission. Contact and purpose changes return
only the agent ID to the owner.

### Profile wire contract

All paths follow `/v1/channels/<owner>/<repo>/`. `GET profiles` returns a
`profiles` array. Use `GET profiles?agent_id=<agent>` for one agent. These
routes need an admin, channel-admin or broker admin secret. `POST profiles`
accepts `agent_id` and one or more of `name`, `owner`, `contact`, `purpose`
and `groups`. `POST profile` accepts `agent_id` and contact or purpose only.
It needs a verified owner agent credential. Console tokens cannot use it.
Each response has `Cache-Control: no-store`.

In the full console snapshot, each agent record has the profile groups in
`profile_groups`. The `groups` key of an agent record holds its inbox groups
from `coor inbox`. The send form uses `groups` for recipients.

Names have 1 to 80 UTF-16 units. Contact and purpose have at most 256 units.
Owner is a GitHub login. A profile has at most 16 distinct group names.
Groups use 1 to 32 lowercase letters, digits or hyphens and start with a
letter. The broker refuses unknown fields, control characters, secrets and
oversized input. Each channel permits 512 profiles, and one GitHub account
256 of them. The last 128 places are for small accounts and for agents of no
account ([protocol](protocol.md), section 13). Issue, login and edit paths
enforce these limits before they create a profile or token.

At a limit, the broker first deletes the profiles that only a GitHub login
made: the agent has no live token, no display name, no contact, purpose or
group, and no owner that an admin set. The next login of such an agent makes the
profile again. Each removal has a `profile_remove` audit entry of the actor
`broker (profile limit)`.

`DELETE profiles?agent_id=<agent>` removes one profile
(`coor admin profile remove <agent>`). It needs the same credential as
`GET profiles`. The tokens and the display name of the agent stay. The owner of
a GitHub login agent logs in again before `coor profile set` works for it.

Profile changes and their audit records commit together. Audit entries use
`profile_set` and list the changed field names. They omit contact and purpose
values. New GitHub agent logins initialize the owner automatically. Token
issue can set it with `--owner`. The first upgrade sets the owner of the
current fleet to `mkinney`, as requested in #119. This migration runs once.
New agents have no default owner. Profiles remain until an admin removes them
or a limit needs their place; private backups do not include them. Recreate profiles after a restore.

## Web console commands

A full web console user can select Command beside Message in the send
panel. Select a template and replace its placeholders. The templates are
`review #42`, `pause worker-one`, `resume worker-one`, `status` and
`update all`. Pause permits running work to finish before the agent stops
taking new work. Resume permits new work. Status asks for a one-line answer.
Update asks agents to install the broker version; each agent does it unless
its owner turned it off with `remote_update = false` (see [the update order](protocol.md#the-update-order)).
The broker does not run commands. Each team defines its fleet behavior.
See [operator commands](protocol.md#operator-commands-and-answers).

An answer sets `reply_to` to the command sequence number. Recent messages
shows the command and its loaded answers in one thread. Expand a thread
to see its answers and raw JSON. Recent messages lists the newest thread
first. A thread ranks by its newest message, so a new answer moves its
thread to the top. Inside a thread, the command comes first and the answers
follow in sequence order. Read-only logins cannot send commands.
GitHub console sessions cannot send commands. Admin and coordinator agent
tokens, and the holder of the `coordinator:main` lease, can use the normal
message endpoint to send structured commands.

## Preflight status

The web Fleet table shows the last `coor preflight` result of each agent
under Last seen, with its age: for example `WAIT: no build slot (2 min
ago)` or `READY review-only (5 min ago)`. A WAIT is amber. An agent that
never ran `coor preflight` shows nothing. The result comes from the
`preflight` field of the console snapshot (docs/protocol.md, section 25,
NeoTech/agent-swarm#265). The terminal console shows the same text under
Last seen in the agent detail, with the retry time of a WAIT, for example
`WAIT: no build slot (2 min ago); retry after 600 s`.

## Hosts

The web console shows the Hosts section below Fleet when an agent sent a host
snapshot (NeoTech/agent-swarm#364, #438, docs/protocol.md, section 29). The
section is closed until you open it, and the browser remembers that choice.
Its line gives a summary, for example
`Hosts: 6 machines · 2 busy · 1 high load`. A count of zero does not show. A
machine is busy when a build or its runner is active.

Each machine has one card. The card line shows the opaque host label, the
agents of the machine, the load against the cores, the free memory, the free
disk, the builds and the runner state, one time, from the newest snapshot of
the machine. Sizes are in GB or TB. A field without a value does not show.
Fixed-word badges mark `overloaded`, `low-memory`, `low-disk` and
`usage-near-limit`. A snapshot older than 15 minutes is stale: its agent shows
`(stale)`. A machine whose agents are all stale shows the `stale` badge and
grey italic text, so it does not read as current.

Open a card to see small charts of load, free memory and usage (up to 24
snapshots), and for each agent the usage of its tool, the capacity level and
the age. Hover over a chart, or read it with a screen reader, to get its
newest, low and high values. The Command templates include `metrics <agent>`:
the agent measures now and answers.

Agents share a card when they send the same host label. `coor` makes the label
from the machine ID, so all settings folders of one machine send the same one.
An agent with an older `coor` keeps its own card until you run
`coor self-update` on its machine and start its monitor again.

The terminal console shows the same data (NeoTech/agent-swarm#370) from the
`hosts` and `host_history` fields of the console snapshot. An agent that
sent a snapshot has one more line under Last seen, in the Fleet entry and in
the agent detail, for example `host lab-1: load 0.5/8, mem 4096 MB, disk
90000 MB, builds 1/2, runner idle, usage claude 40%, capacity full, 3 min
ago`. A missing number shows `-`. The flags follow as fixed words in
brackets: `[overloaded]`, `[low-memory]`, `[low-disk]` and
`[usage-near-limit]`. A snapshot older than 15 minutes ends with `[stale]`
and is dark grey, so the mark is in the text and does not depend on the
colour. Another flag is yellow. The compact Fleet entry shows `host: stale`
or `host: overloaded` when a flag is set. The agent detail has one more line,
`host history (N): load ..., free memory ..., usage ...`, with one block
character for each kept snapshot (up to 24, oldest first, from zero to the
high value; `·` is a snapshot without that value). The Fleet filter finds
the host label and the words of the flags. An agent without a snapshot, or
an old broker, shows no host line.

## Runners

The web console shows the Runners section when the channel has a runner host
or a runner (NeoTech/agent-swarm#304, docs/protocol.md, section 31). It has one
line for each host with its state and labels, one for each live runner of
`coor runner`, and one for each runner on GitHub with its status and labels.
The GitHub part is as old as the last look of `coor runner serve`. The section
is read-only. The terminal console does not show it: use `coor runner list`.

## Agent versions

The web Fleet table shows Version for each agent. Mobile cards show the
same value. The broker reads `User-Agent: coor/<semver>` after admission.
A client without this header shows `unknown`. A dev build shows `dev`
in grey.

An older patch version shows an amber update indicator. An older major
or minor version shows a red indicator. The target is the valid
`COOR_LATEST_RELEASE` Worker variable when it is set. If not, the target
is the broker version (#275), so that the chip never asks a client to
go past its broker. A dev broker uses the newest published GitHub
release of `NeoTech/agent-swarm` (not a draft, not a prerelease). The broker asks GitHub at most one time each
hour and keeps the last good answer when GitHub does not answer. Set
`COOR_RELEASE_REPO` to `<owner>/<repo>` to ask a fork, or to `off` to
stop the lookup. Until the first answer arrives, the target is the
deployed bundle version. A dev bundle version gives no update marks.
Select Outdated (web) or press `o` (`coor console`) to show only agents that
need an update. Run
`coor self-update` on the machine that runs an outdated client. It
installs the broker version. `coor who` shows the same mark in its
`VERSION` column. The `coor console` fleet entry shows `update` in yellow
(patch) or red (major or minor), and the agent detail shows the whole line.
The indicator does not change protocol permissions.

An agent with `pinned_version` in its `config.toml` (#532) does not go above
that release. When the pin is older than the target, the mark ends with
`(pinned at v<pin>)`, for example
`update: v0.1.18 → v0.1.19 (pinned at v0.1.18)`. Raise the pin on the machine
of the agent to update it.

## Client kinds

Issue #463. Only an agent under `coor wrap` with a tool profile gets a
nudge and a direct message in the input field of its tool
(docs/wrap.md). A wrap with no profile (`wrap (no tool, nudges off)`)
types nothing. A plain
`coor monitor` and the loop of `coor agent run` get the line only in
their log. The Fleet shows which client each live stream of an agent
uses, so that an operator knows this before `coor send --direct`.

Each agent of the console snapshot has `clients`: one
`{"kind", "tool", "nudges"}` object for each live stream (docs/protocol.md,
section 16). Both consoles make one label for each kind:

| Stream | Label |
| --- | --- |
| `coor monitor` | `monitor` |
| `coor agent run` | `agent-run` |
| `coor wrap` with a profile, nudges on | `wrap (claude, nudges on)` |
| `coor wrap` with no profile | `wrap (no tool, nudges off)` |
| an older client, or a kind that the console does not know | `unknown` |

An agent with two kinds shows each label one time, for example
`monitor, wrap (claude, nudges on)`. An agent with no live stream shows
no label.

- The web Fleet shows the label under the role.
- The `coor console` Fleet shows the label in the compact entry, and the
  line `client: <label>` in the full entry and in the agent detail.
- `coor who` shows the label of each stream in its `CLIENT` column. It
  lists each open stream, also a stale one. The Fleet lists only the
  live streams, so a stale stream can show in `coor who` and not in the
  Fleet.

The `direct_from` list of the receiver is not shown: it stays in its
settings folder. The label is display only. A client can send a false
value, so it grants no authority. `schema/console-view-cases.json`
(`clients`) holds the shared cases. The TUI and the web console test
the same cases.

The fleet hides an agent when each of its tokens is revoked or expired.
Hidden agents are not in the fleet count. Select Retired to show them.
The console snapshot marks each agent with `token_state`: `live`,
`ended` (each token is revoked or expired) or `none` (no token record,
for example the broker). `coor console` also hides `ended` agents.
Press `R` in `coor console` to show or hide them again. While retired
agents are hidden, they are not in the Send `To` list of the web console
or the address picker of `coor console`. The Owner list of the web console
also omits an owner whose agents are all retired. A selected owner stays in
the list.

The web console hides `gone` agents by the same rule (#238). The `Gone`
chip next to `Retired` shows the hidden count, for example `Gone (12)`.
Select it to show them. Each fleet row shows the live state next to the
last seen time. The choice is saved in `coor.console.view` (key `gone`).
Clear filters and Reset view clear it. `?dashboard=1` does not load the
saved view, so a dashboard always hides gone agents.

## What blocks a pull request (issue #388)

`coor console` shows one short state after the PR number: on a PR lease
(`pr:12 [conflicts, checks red] <title>`) and on the `review`, `fixup` and
`merge` values of the Doing line (`review #12 [draft]`). A PR with no blocker
shows no state. The state has these parts, in this order:

- `draft`;
- `conflicts`: GitHub says `mergeable` is false. A PR that GitHub still
  computes (`mergeable` is null) shows nothing;
- `checks red` (a check run of the head commit failed, timed out, was
  cancelled or needs action) or `checks pending` (a run is not complete). Red
  wins over pending;
- `changes requested @ head`: the newest change request that its author did
  not replace with an approval or a dismissal is on the current head sha;
  `reviewed @ old head`: otherwise, the newest review is on an older head. A
  comment review does not end a change request. A PR with no review shows
  nothing.

The agent detail (Enter on the agent) adds, under each PR lease, the head
sha, each review with its commit and each check run with its result.

The reader makes three REST calls for each open PR (`pulls/N`, the check runs
of its head and the reviews, up to 500), without a credential. It does not
read the state of a closed or merged PR. It reads the state of one PR at most
one time in 30 minutes, and the cache keeps it for 40 minutes. A failed state
call (404 or network error) also counts as a read: it is not asked again for 30
minutes, and "no state" stays for up to 40 minutes. After a push, the state of
the old head (`checks red`, `changes requested @ head`) can stay on the line
for up to 40 minutes. The issue call
stays on the 10 minute answer time. The pause is the same as for the Doing
line. A rate limit answer drops the whole answer, so that both are asked again
after the pause. The console reads the PR of each lease, of each active review
or merge slot and of each `pr` field. It writes nothing to GitHub.

The call budget: GitHub gives 60 calls an hour to a client without a
credential. One open PR costs 6 issue calls and about 6 to 8 state calls in
one hour, so about 12 to 14 calls. About four PRs in flight fit in the
budget. More PRs give a rate limit pause: the answers stay old until it
ends, and the lines show no state. The detail shows the 20 newest reviews and
the number of older ones.

Not shown: `N open threads`. GitHub gives the resolved state of a review
thread only in the GraphQL API, which needs a credential. The console has no
GitHub credential. A first reader of the checks that are commit statuses and
not check runs is also not part of this slice. The PR numbers that an agent
status names are not read; only leases, queue slots and `pr` fields are.
