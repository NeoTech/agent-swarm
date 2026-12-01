# Readable live lease lines

Status: proposed - waits for the maintainer.

## Choice

Use one grid for each live lease in Fleet and Leases. Put the key, title,
chips and age in separate columns. Keep the title on one line. Show an
ellipsis when the title does not fit. Show its full text on hover.
Keep Agent, Role, Last seen and column headers on one line on desktop.
Give Live leases the remaining table width.

Show one priority label and at most two workflow labels. Keep the workflow
label list in one constant. Use the first labels in GitHub order. Show all
labels in the lease hover text. This bounds the chip count at three when
an issue has several workflow labels. Do not show area, source, type or
effort labels as chips. Keep the existing chip background colours. Select
black or white text from WCAG relative luminance.

Use a 3 px amber bar after two hours and a red bar after four hours. Use
bold age text in the same colour and add the hourglass icon. Keep the title
and chip colours. Do not fill the lease background. Use separate colours
for Light and Dark. Keep the expiry warning in the expanded lease details.
The broker time still sets the lease age.

On phones, keep the key, chips and age on the first line. Put the title on
the second line. Do not add a title line when metadata is unavailable.
Keep the existing details control and open state across refreshes.

## Reason

Separate lines prevent adjacent leases from running together. A bounded
chip count leaves more room for the title. The bar and icon identify an
old lease without a change to the title colour or background. One shared
renderer keeps Fleet, Leases and phone cards consistent.

## Options not used

Do not use a comma-separated lease paragraph. Do not show each GitHub
label as a chip. Do not use a background fill for an old lease. Do not
colour its title or chips with the age colour.

## Checks

DOM tests use an agent with three leases and local metadata stubs. The
optional Chromium test checks 1280, 375 and 412 px in Light and Dark. It
checks distinct rows, bounded chips, title truncation, page width, and age
text contrast of at least 4.5:1 against the visible card background.
Run it with `COOR_PLAYWRIGHT_PATH` as for the existing phone layout test.
The existing phone test also checks long agent names on desktop. Bound
the recipient select to the page width at all screen sizes. Update that
test to use the current recipient select and durable send confirmation.
No dependency, broker operation, credential or delivery rule changes.
