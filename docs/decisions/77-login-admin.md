# GitHub sign-in administration

Status: proposed - waits for the maintainer.

## Choices

Use `coor admin login setup` to store both OAuth app values as Worker
secrets. Reuse the installer account selection, deploy credential,
Cloudflare API client and Worker secret API. Do not write the prompt
values to disk. Read both values before the first API write. If a write
fails, report its setting name and status. Do not repeat server error
text, because it can contain an app value. Retry setup after a partial
failure. Do not attempt a rollback that needs the previous secret.

Use `rpassword` 7 for hidden terminal input on Windows, Linux and macOS.
It reads the controlling terminal and restores terminal settings. It
refuses input when no terminal is available. Drop command options,
environment variables and redirected stdin as secret sources. Those
sources can expose values or accept input with echo enabled.

Add authenticated GET to the existing channel login configuration route.
Use the same admin gate as PUT. Return only the saved policy. Keep app
setup separate from channel policy because one app serves many channels.
Use the existing admin settings folder and its private credentials file
for on, off and status. Keep login disabled by default. Disabling login
does not revoke tokens already issued.

## Dependencies

- `rpassword` 7.5.5: Apache-2.0. Hidden terminal prompts.
- `rtoolbox` 0.0.6: Apache-2.0. Terminal support for `rpassword`.
- `windows-sys` 0.61.2: MIT OR Apache-2.0. Windows terminal API bindings.
- `windows-link` 0.2.1: MIT OR Apache-2.0. Windows API linking support.

The last three entries are transitive dependencies. The existing
`windows-sys` 0.52 dependency stays in place for credential access checks.

## Sources

- [Cloudflare Worker secrets API](https://developers.cloudflare.com/api/resources/workers/subresources/scripts/subresources/secrets/)
- [GitHub OAuth app setup](https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/creating-an-oauth-app)
- [rpassword documentation](https://docs.rs/rpassword/7.5.5/rpassword/)
