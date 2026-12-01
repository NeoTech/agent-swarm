# Web console links and filters

Status: proposed - waits for the maintainer.

## Choice

Use the channel as the GitHub repository for `issue:N` lease keys and
`#N` message references. Use `/issues/N` for both issues and pull requests.
GitHub redirects pull request numbers. Use `/pull/N` for a
`file:owner/repo/pr-N` key. For `file:repo/pr-N`, use the channel owner.
Leave other keys as text. Validate repository names before link creation.
Open links in a new tab with `rel="noopener"`.

Keep channel data in DOM text nodes. Create only GitHub links. Do not parse
message text as HTML. No new dependency is necessary.

Use role chips as the owner requested in the issue comment. They replace
the drop-down in the issue body. Include all broker roles. Role and agent
filters affect the fleet. One search affects the fleet, leases and messages.
Search also checks the leases held by each fleet agent. Clear search keeps
the fleet filters. Clear resets all filters.

Sort agents by name first. Header buttons change the sort and its direction.
Sort live leases by count. Keep filters and sort during automatic snapshot
updates. Keep these controls in page memory. Do not save them across a
browser reload. Only the theme uses local storage, under the `theme` key.

Use the supplied colors, card rows and filter bar. Auto theme follows the
browser color preference. Update relative times each minute. Show the full
UTC time on hover.

## Alternatives

A new DOM dependency adds no required function. Do not add one. Tests use
a small DOM model and run the actual inline script in a local Node VM.
Browser visual tests remain a manual check.

Saving filters in local storage can mix filters between channels. Keep
filter state in page memory for this change.
