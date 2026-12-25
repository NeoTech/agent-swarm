# Each earlier login, one read of the file keys, and a full case fold

Issue: #659. Status: taken alone, the maintainer reviews later. It completes
[decision 657](657-one-text-form.md).

## Chosen

- **`access_former` has one row for each account and login.** The table of #657
  had one login for each account. The broker makes the table again with the key
  `(account, login)` and keeps the rows. The name and the two columns stay, so
  the broker of #657 can read and write the new table after a step back.
- **A rename records the earlier login.** Before, only an account that lost its
  login to a different account got a row. The order of the sign-ins changed the
  answer of `approve`.
- **The logins have no limit for each account.** A row needs a rename on GitHub
  and a sign-in after it. A limit would drop an earlier login, and an
  approval by that login could then go to the wrong account.
- **A heartbeat makes the forms of the file keys one time.** The loop changes no
  key and no holder, so the forms stay correct in the transaction. A table
  column with the form was not necessary: it needs a migration, and a new
  Unicode version would make the stored forms wrong.
- **The case fold is small, capital, small for each code point.** ECMAScript has
  no fold function. The dotless i (U+0131) is an exception: its capital is `I`,
  but the Unicode fold keeps it as a different letter.

## Dropped

- A table of `CaseFolding.txt` in the source. The runtime has the same data.
- A regular expression with the flags `iu`. It uses the simple fold, which does
  not join `ß` and `ss`.

## Validation

- `worker/test/access_identity.test.mjs`, `worker/test/file_claims.test.mjs` and
  `cli/src/jq_tests.rs`.
- The fold was compared one time with `str.casefold` of Python (Unicode 16.0)
  for 292276 assigned code points, without the format, space and control
  characters. The groups of equal letters are the same. The
  one difference is the group of the characters that are not visible: the form
  drops them.
