# Windows credential ACLs

Status: proposed - waits for the maintainer

Use the Win32 security APIs through the Windows-only `windows-sys`
dependency (MIT OR Apache-2.0). Check the access control list on the open
file handle. Create new files with a protected list that gives full
access to the file owner through the Windows Owner Rights SID. Set the
list before the first write so that the file cannot inherit read access
from its parent folder.

Use the same list for `coor doctor --fix-permissions` on Windows.
The repair changes access on the three known credential files in the
settings folder. It skips missing files and refuses reparse points.
It does not change ownership or use the network.

The native API avoids a dependency on localized command output. It also
lets the CLI set access at creation. Do not use `icacls` in the CLI.
Keep Windows Credential Manager outside this change, as proposed in #49.

Sources: [creating a DACL](https://learn.microsoft.com/en-us/windows/win32/secbp/creating-a-dacl)
and [security descriptor operations](https://learn.microsoft.com/en-us/windows/win32/secauthz/security-descriptor-operations).
