//! Options of `coor lease take|renew|release|list`; command forms from NeoTech/agent-swarm#7 and NeoTech/agent-swarm#11 (Research 4/7).

use crate::args::{self, Word, Words};
use crate::error::{one_line, CoorError};
use crate::lease_key::{parse_modules, parse_number, KeyFamily, LeaseKey};
use crate::settings::Overrides;

/// The usage text of `coor lease`.
pub const LEASE_USAGE: &str = "\
Usage: coor lease take <key> [--kind <kind>] [--modules <paths>] [--pr <n>] [settings]
       coor lease renew [<key>] [settings]
       coor lease release <key> [--reason <text>] [settings]
       coor lease list [settings]

A lease gives one agent a key. It expires 15 minutes after the last heartbeat,
by the clock of the broker. 'coor monitor' sends the heartbeats.

  <key>             an issue number (1422 or issue:1422), review, file:<path>,
                    or coordinator:main (the holder is the coordinator of the
                    channel: it sets and clears the merge hold and sends typed
                    commands; this lease does not count against the limit)
  take              take a free key, or renew the lease that you hold
  renew             one heartbeat: renew each lease that you hold;
                    with <key>, fail if you do not hold that lease
  release           release a lease that you hold. An admin (or a token with
                    the old role coordinator) can also release the lease of
                    a different agent; the coordinator lease does not give this
  --reason <text>   why you release the lease of a different agent (necessary
                    for the role coordinator); it goes into the channel log
  list              show the live leases of the channel
  --kind <kind>     work (default), research, review or fixup for an issue;
                    coordinator:main has only the kind coordinator
  --modules <paths> the paths that the work changes, divided by ','; an overlap
                    with the lease of a different agent gives a warning
  --pr <n>          the pull request under review (necessary for the review lock)

Exit code 0: done. 4: you do not hold the lease (a different agent holds the
key, or your lease is gone). 1: other failure. 2: bad command line or settings.
A release that got no answer and then finds no lease of the key is done (0).
";

/// What `coor lease` must do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeaseAction {
    Take {
        key: LeaseKey,
        kind: &'static str,
        modules: Vec<String>,
        pr: Option<u64>,
    },
    Renew {
        key: Option<LeaseKey>,
    },
    Release {
        key: LeaseKey,
        /// Why a coordinator or an admin releases the lease of a different agent.
        reason: Option<String>,
    },
    List,
    Help,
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
    let mut reason: Option<String> = None;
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
    let take_only = kind.is_some() || !modules.is_empty() || pr.is_some();
    if verb != "take" && take_only {
        return Err(usage(
            "--kind, --modules and --pr are options of 'coor lease take'",
        ));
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
                KeyFamily::Issue if pr.is_some() => {
                    return Err(usage("only the review lock has --pr"))
                }
                KeyFamily::File if pr.is_some() => {
                    return Err(usage("only the review lock has --pr"))
                }
                KeyFamily::Review if pr.is_none() => {
                    return Err(usage("the review lock needs --pr <number>"))
                }
                KeyFamily::Coordinator if pr.is_some() => {
                    return Err(usage("only the review lock has --pr"))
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
                pr,
            }
        }
        "renew" => LeaseAction::Renew { key },
        "release" => LeaseAction::Release {
            key: need_key(key)?,
            reason,
        },
        "list" if key.is_none() => LeaseAction::List,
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
mod tests {
    use super::*;

    fn parse(list: &[&str]) -> Result<LeaseArgs, CoorError> {
        parse_lease(&list.iter().map(|w| w.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn take_forms() {
        let args = parse(&[
            "take",
            "1422",
            "--modules",
            "crates/post,docs",
            "--modules=crates/sim/",
            "--channel",
            "a/b",
        ])
        .unwrap();
        assert_eq!(args.overrides.channel.as_deref(), Some("a/b"));
        let LeaseAction::Take {
            key,
            kind,
            modules,
            pr,
        } = args.action
        else {
            panic!("not a take")
        };
        assert_eq!((key.as_str(), kind, pr), ("issue:1422", "work", None));
        assert_eq!(modules, vec!["crates/post", "crates/sim", "docs"]);
        let research = parse(&["take", "--kind", "research", "issue:7"])
            .unwrap()
            .action;
        assert!(matches!(
            research,
            LeaseAction::Take {
                kind: "research",
                ..
            }
        ));
        let review = parse(&["take", "review", "--pr", "4410"]).unwrap().action;
        assert!(matches!(
            review,
            LeaseAction::Take {
                kind: "review",
                pr: Some(4410),
                ..
            }
        ));
        let file = parse(&["take", "file:CHANGELOG.md"]).unwrap().action;
        assert!(matches!(file, LeaseAction::Take { kind: "file", .. }));
    }

    #[test]
    fn the_coordinator_lease_is_one_plain_take() {
        let args = parse(&["take", "coordinator:main"]).unwrap();
        match args.action {
            LeaseAction::Take {
                key,
                kind,
                modules,
                pr,
            } => {
                assert_eq!(key.as_str(), "coordinator:main");
                assert_eq!(kind, "coordinator");
                assert!(modules.is_empty());
                assert_eq!(pr, None);
            }
            other => panic!("not a take: {other:?}"),
        }
        assert!(parse(&["take", "coordinator:main", "--kind", "work"]).is_err());
        assert!(parse(&["take", "coordinator:main", "--pr", "3"]).is_err());
        assert!(parse(&["take", "coordinator:main", "--modules", "src"]).is_err());
        assert!(parse(&["release", "coordinator:main"]).is_ok());
    }

    #[test]
    fn issue_kinds_are_labels_without_a_pull_request() {
        for kind in ["work", "research", "review", "fixup"] {
            let args = parse(&["take", "issue:104", "--kind", kind, "--modules", "docs"]).unwrap();
            assert!(
                matches!(args.action, LeaseAction::Take { kind: got, pr: None, .. } if got == kind)
            );
            assert!(parse(&["take", "issue:104", "--kind", kind, "--pr", "1"]).is_err());
        }
        for key in ["review", "file:a"] {
            assert!(parse(&["take", key, "--kind", "fixup", "--pr", "1"]).is_err());
        }
    }

    #[test]
    fn the_other_commands() {
        assert_eq!(
            parse(&["renew"]).unwrap().action,
            LeaseAction::Renew { key: None }
        );
        let renew = parse(&["renew", "7"]).unwrap().action;
        assert!(
            matches!(renew, LeaseAction::Renew { key: Some(ref key) } if key.as_str() == "issue:7")
        );
        let release = parse(&["release", "review"]).unwrap().action;
        assert!(
            matches!(release, LeaseAction::Release { ref key, reason: None } if key.as_str() == "review")
        );
        let forced = parse(&["release", "7", "--reason", "the worker session ended"])
            .unwrap()
            .action;
        assert!(
            matches!(forced, LeaseAction::Release { reason: Some(ref why), .. } if why == "the worker session ended")
        );
        assert_eq!(parse(&["list"]).unwrap().action, LeaseAction::List);
        assert_eq!(parse(&["--help"]).unwrap().action, LeaseAction::Help);
        assert_eq!(parse(&["take", "-h"]).unwrap().action, LeaseAction::Help);
    }

    #[test]
    fn bad_words_are_usage_errors() {
        for bad in [
            vec![],
            vec!["steal", "7"],
            vec!["take"],
            vec!["take", "seven"],
            vec!["take", "7", "8"],
            vec!["take", "7", "--kind", "file"],
            vec!["take", "7", "--kind"],
            vec!["take", "7", "--pr", "1"],
            vec!["take", "7", "--modules", "../x"],
            vec!["take", "7", "--ttl", "9999"],
            vec!["take", "7", "--expires-at", "2099-01-01"],
            vec!["take", "review"],
            vec!["take", "review", "--pr", "0"],
            vec!["take", "review", "--pr", "4410", "--modules", "docs"],
            vec!["take", "file:a", "--pr", "1"],
            vec!["take", "file:a", "--modules", "docs"],
            vec!["release"],
            vec!["release", "7", "--kind", "work"],
            vec!["release", "7", "--reason", ""],
            vec!["release", "7", "--reason", "two\nlines"],
            vec!["release", "7", "--reason"],
            vec!["take", "7", "--reason", "x"],
            vec!["list", "--reason", "x"],
            vec!["renew", "7", "--modules", "docs"],
            vec!["list", "7"],
        ] {
            let err = parse(&bad).unwrap_err();
            assert_eq!(err.exit_code(), 2, "{bad:?}");
            assert!(!err.to_string().contains('\n'));
        }
    }
}
