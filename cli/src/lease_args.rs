//! Options of `coor lease take|renew|release|list`; command forms from NeoTech/agent-swarm#7 and NeoTech/agent-swarm#11 (Research 4/7).

use crate::args::{self, Word, Words};
use crate::error::{one_line, CoorError};
use crate::lease_key::{parse_modules, parse_number, KeyFamily, LeaseKey};
use crate::settings::Overrides;

/// The usage text of `coor lease`.
pub const LEASE_USAGE: &str = concat!(
    "\
Usage: coor lease take <key> [--kind <kind>] [--modules <paths>] [--pr <n>]
                       [--branch <name>] [settings]
       coor lease renew [<key> [--branch <name>] [--pr <n>]] [settings]
       coor lease release <key> [--reason <text>] [settings]
       coor lease list [--jq <expression>] [settings]

A lease gives one agent a key. It expires 15 minutes after the last heartbeat,
by the clock of the broker. 'coor monitor' sends the heartbeats.

  <key>             an issue number (1422 or issue:1422), review, file:<path>,
                    or coordinator:main (the holder is the coordinator of the
                    channel: it sets and clears the merge hold and sends typed
                    commands; this lease does not count against the limit)
  take              take a free key, or renew the lease that you hold
  renew             one heartbeat: renew each lease that you hold;
                    with <key>, fail if you do not hold that lease; with
                    <key> and --branch or --pr, also set the link of that
                    issue lease; a file lease takes only --pr
  release           release a lease that you hold. An admin (or a token with
                    the old role coordinator) can also release the lease of
                    a different agent; the coordinator lease does not give this
  --reason <text>   why you release the lease, at most 200 characters (for
                    example 'needs a person: test evidence'); necessary for
                    the role coordinator to release the lease of a different
                    agent. It goes into the channel log and the console
  list              show the live leases of the channel
  --jq <expression> filter the output of 'list' with a jq expression, as 'gh
                    --jq' does: a string prints without quotes, other values
                    print as one line of JSON. No jq program is necessary. The
                    output is an object, not an array: see the sample below
  --kind <kind>     work (default), research, review or fixup for an issue;
                    coordinator:main has only the kind coordinator
  --modules <paths> the paths that the work changes, divided by ','; an overlap
                    with the lease of a different agent gives a warning
  --pr <n>          the pull request under review (necessary for the review
                    lock), or the pull request of the work of an issue lease
                    or a file lease (file:pr/<n> says: this agent drives PR n)
  --branch <name>   the branch of the work of an issue lease. 'coor lease
                    list' shows the chain: lease, branch, pull request,
                    review slot and merge entry. A take or renew without
                    --branch and --pr keeps the link that the lease has

",
    r#"The JSON of 'coor lease list' is one object on one line. The leases are in the
array 'leases', so a filter starts with '.leases[]', not with '.[]'. A sample
(with line breaks, and 'queue' cut to one field):

  {
    "leases": [
      {
        "op": "take",
        "key": "issue:1422",
        "kind": "work",
        "holder": "m5-worker-2",
        "lease_id": "q3V9x0aT2bK7mN4p",
        "modules": ["crates/post"],
        "expires_at": "2026-11-29T10:30:02.120Z",
        "taken_at": "2026-11-29T10:15:02.120Z",
        "hard_limit": null,
        "overlap": [],
        "pr": 1430,
        "branch": "issue/1422-post",
        "review_slot": null,
        "merge_entry": null
      }
    ],
    "now": "2026-11-29T10:16:00.000Z",
    "queue": { "entries": [] }
  }

'pr' and 'branch' are there only when the lease has them. 'review_slot' and
'merge_entry' are there only when the lease has a pr or a branch: the queue
entry, or null. 'lane' is there only on a lease of 'coor next'. 'now' is the
clock of the broker. 'queue' is the state of the review and merge queues.

Examples:
  coor lease list --jq '[.leases[].key]'
  coor lease list --jq '.leases[] | .key + " " + .holder'
  coor lease list --jq '.leases[] | select(.holder == "m5-worker-2") | .key'

"#,
    "\
Exit code 0: done. 4: you do not hold the lease (a different agent holds the
key, or your lease is gone). 1: other failure. 2: bad command line or settings.
A release that got no answer and then finds no lease of the key is done (0).
"
);

/// What `coor lease` must do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeaseAction {
    Take {
        key: LeaseKey,
        kind: &'static str,
        modules: Vec<String>,
        pr: Option<u64>,
        /// The branch of the work of an issue lease (NeoTech/agent-swarm#188).
        branch: Option<String>,
    },
    Renew {
        key: Option<LeaseKey>,
        /// A new link of the issue or file lease `key`: nothing for a plain heartbeat.
        link: Link,
    },
    Release {
        key: LeaseKey,
        /// Why a coordinator or an admin releases the lease of a different agent.
        reason: Option<String>,
    },
    /// `--jq` filters the list (#393). Only this read-only verb has it: a take, renew or release
    /// has changed the lease before the filter could fail, so it prints the plain answer.
    List {
        jq: Option<String>,
    },
    Help,
}

/// The branch and pull request of the work of an issue lease (NeoTech/agent-swarm#188). A file lease has
/// only the pull request (NeoTech/agent-swarm#425).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Link {
    pub branch: Option<String>,
    pub pr: Option<u64>,
}

impl Link {
    pub fn is_empty(&self) -> bool {
        self.branch.is_none() && self.pr.is_none()
    }
}

/// A branch name in the one form that the broker accepts: 1 to 200
/// characters of `A-Z a-z 0-9 . _ / -`, the first one a letter or a digit,
/// no `..` and no `//` (worker/src/lease_rules.ts, `isBranch`).
pub fn parse_branch(text: &str) -> Option<String> {
    let mut bytes = text.bytes();
    let first = bytes.next()?;
    let good = first.is_ascii_alphanumeric()
        && text.len() <= 200
        && bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'-'))
        && !text.contains("..")
        && !text.contains("//");
    good.then(|| text.to_string())
}

/// The parsed words after `coor lease`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeaseArgs {
    pub overrides: Overrides,
    pub action: LeaseAction,
}

fn usage(text: impl Into<String>) -> CoorError {
    CoorError::Usage(text.into())
}

/// Parse the words after `coor lease`.
pub fn parse_lease(words: &[String]) -> Result<LeaseArgs, CoorError> {
    let mut overrides = Overrides::default();
    let mut plain: Vec<String> = Vec::new();
    let mut kind: Option<String> = None;
    let mut modules: Vec<String> = Vec::new();
    let mut pr: Option<u64> = None;
    let mut branch: Option<String> = None;
    let mut reason: Option<String> = None;
    let mut jq: Option<String> = None;
    let mut help = false;
    let mut reader = Words::new(words);
    while let Some(word) = reader.next() {
        let (name, inline) = match word {
            Word::Option(name, inline) => (name, inline),
            Word::Plain(text) => {
                plain.push(text);
                continue;
            }
        };
        match name.as_str() {
            "help" => help = true,
            "kind" => kind = Some(reader.value(&name, inline)?),
            "modules" => modules.push(reader.value(&name, inline)?),
            "reason" => reason = Some(args::reason(reader.value(&name, inline)?)?),
            "jq" => crate::jq::option(&mut jq, &mut reader, inline)?,
            "branch" => {
                let text = reader.value(&name, inline)?;
                branch = Some(parse_branch(&text).ok_or_else(|| {
                    usage("the option --branch needs a branch name: letters, digits, '.', '_', '/' and '-', no '..' and no '//'")
                })?);
            }
            "pr" => {
                let text = reader.value(&name, inline)?;
                pr = Some(
                    parse_number(&text)
                        .ok_or_else(|| usage("the option --pr needs a pull request number"))?,
                );
            }
            _ => {
                if !args::settings_option(&mut overrides, &mut reader, &name, inline)? {
                    return Err(args::unknown("lease", &name));
                }
            }
        }
    }
    if help {
        return Ok(LeaseArgs {
            overrides,
            action: LeaseAction::Help,
        });
    }
    let mut plain = plain.into_iter();
    let verb = plain.next().ok_or_else(|| {
        usage("coor lease needs take, renew, release or list; run 'coor lease --help'")
    })?;
    let key = plain
        .next()
        .map(|word| LeaseKey::parse(&word).map_err(CoorError::Usage))
        .transpose()?;
    if plain.next().is_some() {
        return Err(usage(format!(
            "coor lease {} takes one key; run 'coor lease --help'",
            one_line(&verb)
        )));
    }
    let take_only = kind.is_some() || !modules.is_empty();
    if verb != "take" && take_only {
        return Err(usage(
            "--kind and --modules are options of 'coor lease take'",
        ));
    }
    let link = Link { branch, pr };
    if verb != "take" && verb != "renew" && !link.is_empty() {
        return Err(usage(
            "--branch and --pr are options of 'coor lease take' and 'coor lease renew'",
        ));
    }
    if verb != "list" && jq.is_some() {
        return Err(usage("--jq is an option of 'coor lease list'"));
    }
    if verb != "release" && reason.is_some() {
        return Err(usage("--reason is an option of 'coor lease release'"));
    }
    let need_key = |key: Option<LeaseKey>| {
        key.ok_or_else(|| {
            usage(format!(
                "coor lease {verb} needs a key; run 'coor lease --help'"
            ))
        })
    };
    let action = match verb.as_str() {
        "take" => {
            let key = need_key(key)?;
            let kind = key.kind(kind.as_deref()).map_err(CoorError::Usage)?;
            let modules = parse_modules(&modules).map_err(CoorError::Usage)?;
            match key.family() {
                KeyFamily::Coordinator if link.pr.is_some() => {
                    return Err(usage(
                        "only the review lock, an issue lease and a file lease have --pr",
                    ))
                }
                KeyFamily::Review | KeyFamily::File | KeyFamily::Coordinator
                    if link.branch.is_some() =>
                {
                    return Err(usage("only an issue lease has --branch"))
                }
                KeyFamily::Review if link.pr.is_none() => {
                    return Err(usage("the review lock needs --pr <number>"))
                }
                KeyFamily::Review | KeyFamily::File | KeyFamily::Coordinator
                    if !modules.is_empty() =>
                {
                    return Err(usage("only an issue lease has --modules"))
                }
                _ => {}
            }
            LeaseAction::Take {
                key,
                kind,
                modules,
                pr: link.pr,
                branch: link.branch,
            }
        }
        "renew" => {
            // A new link is for one issue or file lease: the key names it.
            match &key {
                None if !link.is_empty() => {
                    return Err(usage(
                        "coor lease renew --branch or --pr needs the key of the lease",
                    ))
                }
                Some(key) if link.branch.is_some() && key.family() != KeyFamily::Issue => {
                    return Err(usage("only an issue lease has --branch"))
                }
                Some(key)
                    if link.pr.is_some()
                        && !matches!(key.family(), KeyFamily::Issue | KeyFamily::File) =>
                {
                    return Err(usage(
                        "only an issue lease and a file lease have --pr on a renew",
                    ))
                }
                _ => {}
            }
            LeaseAction::Renew { key, link }
        }
        "release" => LeaseAction::Release {
            key: need_key(key)?,
            reason,
        },
        "list" if key.is_none() => LeaseAction::List { jq },
        "list" => return Err(usage("coor lease list takes no key")),
        _ => {
            return Err(usage(format!(
                "unknown lease command '{}': use take, renew, release or list",
                one_line(&verb.chars().take(40).collect::<String>())
            )))
        }
    };
    Ok(LeaseArgs { overrides, action })
}

#[cfg(test)]
#[path = "lease_args_tests.rs"]
mod tests;
