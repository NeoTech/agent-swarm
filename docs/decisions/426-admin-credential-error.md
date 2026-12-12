# The error for a missing admin credential

Status: proposed. Decided by the worker of #426. The maintainer can change it.

## Problem

`coor token issue ... --home ~/.coor` failed with "no credentials file:
write the line token = ..." when the admin credential was in
`~/.coor/admin/`. The text tells a person to write a token by hand. The
correct step is to select the admin folder.

## Chosen

- **One error for each command that uses the admin credential.** `coor
  token` and `coor admin access|alias|console|login|notes|profile` load it
  with the same function (`credentials::load_admin`), so each of them gets
  the new text. The error says which credential is necessary, which folder
  has none, and what to do next.
- **What to do next**, in this order:
  1. `try --home <folder>` for at most three folders directly below the
     settings folder.
  2. If there is no such folder, and `coor install` left
     `credentials-admin` in the settings folder: copy that file to an admin
     folder.
  3. Else: use the folder of an admin, or set one up with
     `docs/admin-guide.md`.
- **Which folder counts.** A folder with an `admin_secret` counts and comes
  first. The credentials file does not show the role of a token, so a
  folder with only a token counts when "admin" is in its name and the token
  is for the channel. Thus the error does not send an admin to the folder
  of a worker. A folder with "admin" in its name and a file that coor
  refuses (not private, not valid) comes last: `--home` with that folder
  then shows the repair step.
- **When.** There is no credentials file, or the file has no
  `admin_secret` and no token for the channel. A file with a bad value
  keeps the error that says what is bad.
- The error shows folder names only, never a part of a credentials file.
- An error line is cut at 300 characters. Thus the next step comes before
  the roles, and only the first folder has its full path.

## Dropped

- **Use the admin folder automatically.** A command must not take more
  permission than the person selected.
- **Point at `coor admin` setup.** The issue gives this as one of two
  options. There is no `coor admin setup` command: `coor admin login setup`
  configures the GitHub OAuth app. The admin guide has the real steps.
- **Search the parent folder or the full home folder.** Each agent has its
  own settings folder. An error in one must not list the others.
- **A request to the broker for the role of each token.** An error message
  must not use a credential that the person did not select.
- **Commands that use an agent token** (for example `coor send`) keep their
  text: there, the line `token = "..."` is correct.
