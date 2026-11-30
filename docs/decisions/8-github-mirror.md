# 8. GitHub lease mirror and webhooks

**Status**: superseded by [decision 96](96-remove-github-app.md).

The maintainer removed this integration in issue #96 on 2026-11-30.
The following text is historical. Do not use its setup instructions.

## GitHub App

- **Chosen**: use an App installed on one repository. Give the App
  **Issues: Read and write** and **Pull requests: Read-only**. The second
  permission lets GitHub send pull request events. The broker requests an
  installation token scoped to the configured repository and Issues write
  access. It keeps the token in memory and uses the expiry from GitHub.
- **Why**: Research 7/7 in #11 recommends an App. Its installation token has
  a short life and has a separate identity.
- **Dropped**: a personal access token. It ties the posts to a person.

## Claims and drift

- **Chosen**: write the mirror queue in the same transaction as the lease.
  An alarm sends the GitHub updates. A failure keeps the queue entry for
  another attempt. The alarm schedules the first attempt for about one
  second later. Release and expiry remove the App's claim. A lease that
  ends before its first mirror attempt makes no claim. Keep an existing
  GitHub claim that the App did not create.
- **Chosen**: use the lease ID in the App's claim comment to find it again
  after a failed response. Use `branch pending` in the comment because the
  lease has no branch field.
- **Chosen**: the first alarm after the channel starts and each hourly check
  read the `claimed` and `in-review` labels. Report a live lease without
  either label in a `github_claim_drift` event. Keep the broker lease and
  leave the GitHub labels as they are. A lease taken before the mirror is
  enabled can cause a drift report.
- **Why**: a GitHub fault must not make a broker lease fail. A broker outage
  must not change a claim on GitHub. GitHub holds the record of the work.
- **Dropped**: change the lease table from a GitHub label. The broker clock
  and the lease holder control the lease.

GitHub gives one `claimed` label to each issue. A maintainer who takes over an
App claim can delete the App's comment before changing the labels. The
broker then leaves the label in place on release or expiry.

## Deliveries and the dispatcher

- **Chosen**: verify the HMAC over the bounded raw body before JSON parsing.
  Store the delivery ID, event and issue cache update in one transaction.
  GitHub signs the body. The broker uses the delivery header as the retry key.
  Keep the issue number, state, times and standard Pick labels. The event
  holds the action and item number. Issue text and comment text stay on
  GitHub.
- **Chosen**: use the authenticated cache as an input for
  `coor next --issues`. The CLI reads GitHub by default. Use the default
  if you need historical issues, current labels or claim comments.
- **Why**: #9 keeps the Pick order in the CLI. The webhook cache starts
  with the first delivery and covers the issues that GitHub sends.
- **Dropped**: use the cache as the default issue source before it has a
  complete list. That could omit open issues or contributor claims.

## Activate the integration

The maintainer creates and installs the App. Configure these Worker values
on the broker that serves the repository.

| Worker value | Content |
| --- | --- |
| `COOR_GITHUB_REPO` | Repository name in the form `owner/repo` |
| `COOR_GITHUB_APP_ID` | Numeric App ID |
| `COOR_GITHUB_INSTALLATION_ID` | Numeric installation ID |
| `COOR_GITHUB_PRIVATE_KEY` | Worker secret with the App private key in PKCS#8 PEM format |
| `COOR_GITHUB_WEBHOOK_SECRET` | Worker secret with the App webhook secret |

GitHub supplies a PKCS#1 key. Use `openssl pkcs8 -topk8 -nocrypt` to convert it
to PKCS#8. Pass the result directly to the Worker secret input. Use a
private input file and keep the key out of terminal output.

Set the App webhook URL to the Worker address followed by
`/v1/github/webhook`. Subscribe to **Issues** and **Pull request** events.
Make an authenticated request to the configured channel to start the
channel and its first drift check.

The cache route is `GET /v1/channels/<owner>/<repo>/github/issues`. It needs a
channel token with read access. Save its JSON response to a file and pass
that file to `coor next --issues` to use the cached issue list.

GitHub describes the
[installation token API](https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/generating-an-installation-access-token-for-a-github-app)
and [delivery signature check](https://docs.github.com/en/webhooks/using-webhooks/validating-webhook-deliveries).
