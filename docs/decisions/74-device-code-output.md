# Device code output

Status: proposed - waits for the maintainer. Implements the output requested
in issue #74.

Print the GitHub device code on its own line with four spaces before it.
Put one blank line before and after the code. Do not add punctuation to
the code line. Keep the instruction and the verification URL above it.

This format lets the user copy the code without a final period. Replace
the old single-line format. Keep the exact-output test in
`cli/src/login_tests.rs`, which is the test module for `cli/src/login.rs`.

No protocol or authorization decision changes. No maintainer choice is
needed.
