# 295: a type-ahead To box in the web console Send form

Issue #295. Decision taken alone by an issue worker (AGENTS.md, Autonomous
Work Law).

## Chosen

- The To field is a WAI-ARIA combobox: an `<input role="combobox">` with
  `aria-autocomplete="list"`, `aria-expanded`, `aria-controls`,
  `aria-activedescendant`, and a `<ul role="listbox">` of `role="option"`
  items. This follows the public WAI-ARIA Authoring Practices pattern
  "Editable Combobox With List Autocomplete".
- The list is a normal page element with `overflow-y: auto` and a maximum
  height of half the viewport. It does not use the native picker of the
  phone, which stopped after one screen on iOS.
- The filter is a case-insensitive substring match on the agent id, the
  display name and the role.
- Send takes a recipient only when the text is exactly one recipient id or
  exactly one display name (case-insensitive). A role or a partial text never
  selects a recipient. Send stays disabled for other text, and the Send
  handler checks again before it posts. The broker check of `to` stays.
- The known recipients stay as before: `all`, the channel groups, and the
  listed agents (rules of #162 and #238). Groups stay because the old list
  had them; the issue text names only agents and `all`.
- Templates and command mode do not change the To text, as before. A test
  pins that they keep the chosen recipient.
- A refresh rebuilds the option list only when the set of recipients
  changes, so a refresh does not move the list while the user scrolls it.

## Dropped

- `<input list>` with `<datalist>`: the datalist filter and display differ
  between browsers (iOS Safari shows few suggestions and matches only the
  value), and it cannot match on the role or show the display name in a
  consistent way.
- A third-party combobox library: AGENTS.md permits no new dependency for
  this issue.
