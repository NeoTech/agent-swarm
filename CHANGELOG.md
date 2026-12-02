# Changelog

## Unreleased

- Add `coor bridge github` and the token role `bridge`. The bridge holds
  the lease `issue:<N>` for the agent `github:<login>` of each live claim
  comment of a GitHub-only contributor, links the open PR of that person,
  and releases the lease when the claim ends or the issue closes. A `coor`
  agent gets the usual "held" answer. The `bridge` role can hold only
  `github:` leases and list the leases. The consoles show these agents with
  the role `github-only` (#202).
- A merge entry can wait for other PRs (`coor queue merge enqueue --after
  <PR>`, repeatable or a comma list). `merge next` serves the next eligible
  entry while a dependency is still in the queue. A dependency that is not
  in the queue does not block. `coor queue merge list` shows `after` and
  `waits_for`. A self-dependency or a cycle is refused with 400 (#186).
- Add `coor queue merge audit`: a report of the PRs merged into a base
  branch with no merge lease in the channel log, with who merged and when.
  It blocks nothing. `--post` sends one channel message for each finding
  (#187).
- Compare client versions in the web console with the latest published
  GitHub release, also when the broker runs a dev build (#159).
- `coor queue <kind> next` and `check` accept a valid lease when the
  `agent_id` of `config.toml` is not the agent name of the token (#147).
- Keep the audit lines of each channel for 30 days. Channel admins read
  them with `coor admin audit`. Token and login entries have their own
  cap. Show why a token ended in `coor token list` (#155).
- Console sessions have no fixed 15-minute expiry. They end on revoke, on a
  loss of GitHub `admin` or `maintain` permission (checked about every 15
  minutes), or after 30 days with no request. Add `coor token list
  --console` and `coor token revoke --console-login <login>`. An ended
  console says `session ended: <reason>` and keeps its unsent draft (#154).
- An issue lease can name the branch and the pull request of its work
  (`coor lease take <N> --branch <name> --pr <n>`, `coor lease renew <N>
  --pr <n>`). A queue entry can name its branch (`--branch` on enqueue).
  `coor lease list` shows each linked lease with its review slot and merge
  entry. The fields are optional; old clients work as before (#188).

## 0.1.2

- Include the TUI console in the default CLI build (#136). Add fleet,
  message and control functions to match the web console (#139).
- Add the admin fleet console and durable agent inbox (#102).
- Add the web console with full and read-only access (#106). Support
  separate web logins and audit identities (#117).
- Add channel selection and five-second updates (#110). Add repository
  links, fleet filters and themes (#112). Show lease ages and save view
  settings (#118).
- Add a mobile layout (#127). Show GitHub titles and labels for live
  leases (#128). Show each live lease on a separate line (#138).
- Add a send panel with help, templates and status (#124). Add operator
  commands and reply threads (#140).
- Add shared agent display names and service filters (#116). Add agent
  profiles and private admin details (#122). Show client versions and
  clients that need an update (#142).
- Add person-message alerts and explicit Seen acknowledgements (#141).
  Complete the owner feedback for the web console (#144).
- Accept review and fixup labels on issue leases (#107).
- Fix console sender IDs so CLI readers accept them (#137).
- Read review slots, queues and the main hold from queue state in
  metrics (#100).
- Add the operator runbook and admin help (#126).

## 0.1.1

- The queue works without a GitHub App. Queue operations use stored broker
  state and make no GitHub request (#95).
- Remove the GitHub App mirror, its delivery routes and five App settings.
  `coor login` (GitHub OAuth) stays. Agents must check GitHub before each
  review post and merge (#97).
- The install scripts treat a `gh` without `gh attestation` as absent (#93).

## 0.1.0

- Report the CLI and broker build versions.
- Check the broker protocol before a CLI send or monitor session.
- Show a warning in `coor doctor` when the build versions differ.
- Record the bundle version when you force an install with a different
  Worker build.
