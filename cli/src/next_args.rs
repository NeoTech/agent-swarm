//! Options of `coor next`; command form from NeoTech/agent-swarm#9 (`coor next [--lane bug|enhancement] [--effort <e>]`).

use std::path::PathBuf;

use crate::args::{self, Word, Words};
use crate::error::{one_line, CoorError};
use crate::message;
use crate::pick_rules::is_lane_name;
use crate::settings::Overrides;

/// The usage text of `coor next`.
pub const NEXT_USAGE: &str = "\
Usage: coor next [--lane <lane>] [--effort <effort>] [--issues <file>]
                 [--rules <file>] [--dry-run [--jq <expression>]] [--nonce <key>] [settings]

Give the next free issue by the Pick order, and take its lease in the same
step. Two agents never get the same issue. The answer is the lease object on
one line of JSON: 'key' is issue:<N>.

  --lane <lane>      only this lane: bug or enhancement
  --effort <effort>  only issues with the label effort:<effort>
  --issues <file>    read the open issues from a JSON file ('-' is stdin) and
                     do not run 'gh'. The format is that of
                     'gh issue list --json number,labels,createdAt,comments'
  --rules <file>     a Pick order file in place of the built-in one
  --dry-run          print the order of the free issues by the issue list
                     only. It does not call the broker and takes no lease
  --jq <expression>  with --dry-run only: filter its JSON line, as 'gh --jq'
                     does. A run that takes a lease refuses --jq
  --nonce <key>      the retry key of an earlier run that got no answer

Without --issues, coor runs 'gh issue list' for the channel. The program name
comes from COOR_GH (default: gh). The broker never gets a GitHub token.
With no --lane, the lanes are merged: the lower priority number comes first.
An issue with no priority label is not given, unless the Pick order file sets
default_priority (\"last\" or a priority label).

A claim comment of a contributor with no comment in the last 48 hours is
checked with 'gh pr list' and 'gh api graphql': an open pull request or a
branch commit in the last 48 hours keeps the claim live. With --issues, such
a claim holds its issue.

The lease is not the GitHub claim. After exit code 0, set the 'claimed' label
and write the claim comment, as the process rules say.

Exit code 0: you hold the lease of the printed issue. 5: no issue is free.
1: other failure (broker or GitHub not reachable): no lease was printed, use
the GitHub claim rules. 2: bad command line or settings.
";

/// The parsed options of `coor next`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NextArgs {
    pub overrides: Overrides,
    pub lane: Option<String>,
    pub effort: Option<String>,
    /// The file of `--issues`. `-` is stdin.
    pub issues: Option<PathBuf>,
    pub rules: Option<PathBuf>,
    pub dry_run: bool,
    pub nonce: Option<String>,
    /// `--jq` of `--dry-run` (#393).
    pub jq: Option<String>,
    pub help: bool,
}

fn usage(text: impl Into<String>) -> CoorError {
    CoorError::Usage(text.into())
}

/// True for the last part of an effort label: `a-z 0-9 -`, 1 to 32 characters.
fn is_effort(word: &str) -> bool {
    (1..=32).contains(&word.len())
        && word
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Parse the words after `coor next`.
pub fn parse_next(words: &[String]) -> Result<NextArgs, CoorError> {
    let mut parsed = NextArgs::default();
    let mut reader = Words::new(words);
    while let Some(word) = reader.next() {
        let (name, inline) = match word {
            Word::Option(name, inline) => (name, inline),
            Word::Plain(text) => {
                return Err(usage(format!(
                    "coor next takes no argument '{}'; run 'coor next --help'",
                    one_line(&text.chars().take(40).collect::<String>())
                )))
            }
        };
        match name.as_str() {
            "help" => parsed.help = true,
            "dry-run" if inline.is_none() => parsed.dry_run = true,
            "dry-run" => return Err(usage("the option --dry-run takes no value")),
            "jq" => crate::jq::option(&mut parsed.jq, &mut reader, inline)?,
            "lane" => {
                let lane = reader.value(&name, inline)?;
                if !is_lane_name(&lane) {
                    return Err(usage(
                        "the option --lane needs a lane name: a-z, 0-9 and '-'",
                    ));
                }
                parsed.lane = Some(lane);
            }
            "effort" => {
                let effort = reader.value(&name, inline)?;
                if !is_effort(&effort) {
                    return Err(usage("the option --effort needs the last part of an effort label: low, medium, high or max"));
                }
                parsed.effort = Some(effort);
            }
            "issues" => parsed.issues = Some(PathBuf::from(reader.value(&name, inline)?)),
            "rules" => parsed.rules = Some(PathBuf::from(reader.value(&name, inline)?)),
            "nonce" => {
                let nonce = reader.value(&name, inline)?;
                if !message::is_nonce(&nonce) {
                    return Err(usage(
                        "bad --nonce: use 8 to 64 characters of A-Z a-z 0-9 _ -",
                    ));
                }
                parsed.nonce = Some(nonce);
            }
            _ => {
                if !args::settings_option(&mut parsed.overrides, &mut reader, &name, inline)? {
                    return Err(args::unknown("next", &name));
                }
            }
        }
    }
    if parsed.dry_run && parsed.nonce.is_some() {
        return Err(usage(
            "--nonce has no use with --dry-run: a dry run takes no lease",
        ));
    }
    // #393: a run without --dry-run takes a lease first; a filter error after it would hide the lease.
    if parsed.jq.is_some() && !parsed.dry_run && !parsed.help {
        return Err(crate::jq::only_for("coor next --dry-run"));
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(list: &[&str]) -> Result<NextArgs, CoorError> {
        parse_next(&list.iter().map(|w| w.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn the_options() {
        assert_eq!(parse(&[]).unwrap(), NextArgs::default());
        let args = parse(&[
            "--lane",
            "bug",
            "--effort=high",
            "--issues",
            "-",
            "--rules",
            "r.toml",
            "--channel",
            "a/b",
            "--nonce",
            "retry-key-1",
        ])
        .unwrap();
        assert_eq!(
            (args.lane.as_deref(), args.effort.as_deref()),
            (Some("bug"), Some("high"))
        );
        assert_eq!(
            (args.issues, args.rules),
            (Some(PathBuf::from("-")), Some(PathBuf::from("r.toml")))
        );
        assert_eq!(args.overrides.channel.as_deref(), Some("a/b"));
        assert_eq!(args.nonce.as_deref(), Some("retry-key-1"));
        assert!(parse(&["--dry-run"]).unwrap().dry_run);
        assert!(parse(&["-h"]).unwrap().help);
        let dry = parse(&["--dry-run", "--jq", ".candidates[].issue"]).unwrap();
        assert_eq!(dry.jq.as_deref(), Some(".candidates[].issue"));
    }

    #[test]
    fn jq_needs_dry_run() {
        for bad in [
            vec!["--jq", "."],
            vec!["--dry-run", "--jq", ".["],
            vec!["--dry-run", "--jq"],
        ] {
            let err = parse(&bad).unwrap_err();
            assert_eq!(err.exit_code(), 2, "{bad:?}");
            assert!(err.to_string().contains("--jq"), "{bad:?}: {err}");
        }
        assert!(parse(&["--jq", ".", "--help"]).unwrap().help);
    }

    #[test]
    fn bad_words_are_usage_errors() {
        for bad in [
            vec!["1422"],
            vec!["--lane"],
            vec!["--lane", "Bug"],
            vec!["--lane", "bug lane"],
            vec!["--effort", "HIGH"],
            vec!["--effort", ""],
            vec!["--dry-run=yes"],
            vec!["--nonce", "short"],
            vec!["--dry-run", "--nonce", "retry-key-1"],
            vec!["--budget", "5"],
            vec!["--split"],
            vec!["--ttl", "9999"],
            vec!["--github-token", "x"],
        ] {
            let err = parse(&bad).unwrap_err();
            assert_eq!(err.exit_code(), 2, "{bad:?}");
            assert!(!err.to_string().contains('\n'));
        }
    }
}
