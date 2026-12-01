# Phone layout for the web console

Status: proposed - waits for the maintainer.

## Choice

Use a 700 px breakpoint. Show the existing fleet rows as cards below this
width. Keep one set of rows for filtering, sorting, links and lease ages.
Show the column names on each card. Use a select control for the sort key
and direction. Save the same sort setting for both layouts.

Put the filters in a native details element. Close it on phones and open
it on larger screens. Update this state when the viewport crosses the
breakpoint. Let role buttons scroll sideways on phones.

Use native details elements for leases and messages. On phones, show one
line with an ellipsis when closed. Open the full text on tap. Keep open
items open across refreshes. Show exact times in the status line on tap
or keyboard activation. Keep the existing theme and viewport settings.
Use 44 px controls and 16 px input text on phones.

## Reason

CSS can change the layout without a second copy of the data. Native HTML
controls support touch and keyboard use. The change needs no production
dependency, broker operation or credential change. Channel data still uses
DOM text nodes. The existing permission checks and send retry rules apply.

## Options not used

Do not create a second fleet renderer for phones. It can show different
state after a refresh. Do not hide page overflow to mask a layout error.
Allow role buttons to scroll within their own container.

## Scope and checks

Issue #120 is open. Its recipient select, templates and help controls are
not in this branch. This change makes the current Send fields full width.
The same styles support select controls in that panel. Issue #120 still
owns its new behavior.

Use mocked snapshots and sends for browser tests. No test needs an account,
a credential or the user's settings folder. The browser layout test uses
an optional Playwright installation outside the repository. This avoids
a new dependency in the normal Worker install.

After `npm run build` in `worker/`, run the layout test with a local
Playwright module and installed browser engines:

```sh
COOR_PLAYWRIGHT_PATH=/path/to/playwright/index.mjs \
COOR_BROWSER_ENGINES=chromium,webkit \
node --test test/web_console_mobile_layout.test.mjs
```

Without `COOR_PLAYWRIGHT_PATH`, the normal Worker suite skips this browser
test. The DOM regression tests still run. The layout test checks 375 px,
412 px and 1024 px in both themes and with both access levels. It checks
page width, filter access, item expansion, time inspection and a mocked send.

The local Chromium matrix passes. Local WebKit started, but page setup
stalled on this host. Safari and physical phone keyboard checks remain
unverified. Do not treat Chromium results as Safari results.
