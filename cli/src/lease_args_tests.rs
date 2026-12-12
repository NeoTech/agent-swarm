//! Tests of the `coor lease` options (cli/src/lease_args.rs).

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
        ..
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
            ..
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
        // An issue lease can name the pull request of its work (NeoTech/agent-swarm#188).
        assert!(matches!(
            parse(&["take", "issue:104", "--kind", kind, "--pr", "1"])
                .unwrap()
                .action,
            LeaseAction::Take { pr: Some(1), .. }
        ));
    }
    for key in ["review", "file:a"] {
        assert!(parse(&["take", key, "--kind", "fixup", "--pr", "1"]).is_err());
    }
}

#[test]
fn the_other_commands() {
    assert_eq!(
        parse(&["renew"]).unwrap().action,
        LeaseAction::Renew {
            key: None,
            link: Link::default()
        }
    );
    let renew = parse(&["renew", "7"]).unwrap().action;
    assert!(
        matches!(renew, LeaseAction::Renew { key: Some(ref key), ref link } if key.as_str() == "issue:7" && link.is_empty())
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
    assert_eq!(
        parse(&["list"]).unwrap().action,
        LeaseAction::List { jq: None }
    );
    // #393: --jq belongs to the read-only list; a bad expression is refused at parse time.
    assert_eq!(
        parse(&["list", "--jq", ".leases[].key"]).unwrap().action,
        LeaseAction::List {
            jq: Some(".leases[].key".into())
        }
    );
    for bad in [
        vec!["list", "--jq", ".["],
        vec!["list", "--jq"],
        vec!["list", "--jq", ""],
        vec!["list", "--jq", ".a", "--jq", ".b"],
        vec!["take", "issue:7", "--jq", "."],
        vec!["renew", "--jq", "."],
        vec!["release", "issue:7", "--jq", "."],
    ] {
        assert_eq!(parse(&bad).unwrap_err().exit_code(), 2, "{bad:?}");
    }
    assert_eq!(parse(&["--help"]).unwrap().action, LeaseAction::Help);
    assert_eq!(parse(&["take", "-h"]).unwrap().action, LeaseAction::Help);
}

/// #427: the sample of the `coor lease list` JSON in the help is valid JSON, and each example
/// of the help gives a result on it.
#[test]
fn the_help_sample_of_the_list_fits_the_jq_examples_of_the_help() {
    let start = LEASE_USAGE.find("\n  {\n").unwrap();
    let end = LEASE_USAGE.find("\n  }\n").unwrap() + "\n  }\n".len();
    let sample: serde_json::Value = serde_json::from_str(&LEASE_USAGE[start..end]).unwrap();
    let results: Vec<Vec<String>> = LEASE_USAGE
        .lines()
        .filter_map(|line| line.strip_prefix("  coor lease list --jq '"))
        .map(|rest| {
            let expression = rest.strip_suffix('\'').unwrap();
            crate::jq::Jq::compile(expression)
                .unwrap()
                .apply(&sample)
                .unwrap()
        })
        .collect();
    assert_eq!(
        results,
        [
            ["[\"issue:1422\"]"],
            ["issue:1422 m5-worker-2"],
            ["issue:1422"]
        ]
    );
    // The filter of the issue fails on this shape: the leases are not at the top.
    assert!(crate::jq::Jq::compile("[.[]|.key]")
        .unwrap()
        .apply(&sample)
        .is_err());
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
        vec!["take", "7", "--pr", "0"],
        vec!["take", "7", "--branch", "a..b"],
        vec!["take", "review", "--pr", "4410", "--branch", "x"],
        vec!["take", "file:a", "--branch", "x"],
        vec!["take", "coordinator:main", "--branch", "x"],
        vec!["renew", "--branch", "x"],
        vec!["renew", "--pr", "3"],
        vec!["renew", "review", "--pr", "3"],
        vec!["release", "7", "--branch", "x"],
        vec!["list", "--pr", "3"],
        vec!["take", "7", "--modules", "../x"],
        vec!["take", "7", "--ttl", "9999"],
        vec!["take", "7", "--expires-at", "2099-01-01"],
        vec!["take", "review"],
        vec!["take", "review", "--pr", "0"],
        vec!["take", "review", "--pr", "4410", "--modules", "docs"],
        vec!["take", "file:a", "--pr", "0"],
        vec!["renew", "file:a", "--branch", "x"],
        vec!["renew", "file:a", "--pr", "1", "--branch", "x"],
        vec!["renew", "coordinator:main", "--pr", "1"],
        vec!["release", "file:a", "--pr", "1"],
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

#[test]
fn the_link_options_of_take_and_renew() {
    let take = parse(&["take", "188", "--branch", "issue/188-link", "--pr", "202"])
        .unwrap()
        .action;
    assert!(matches!(
        take,
        LeaseAction::Take { pr: Some(202), branch: Some(ref b), .. } if b == "issue/188-link"
    ));
    let plain = parse(&["take", "188"]).unwrap().action;
    assert!(matches!(
        plain,
        LeaseAction::Take {
            pr: None,
            branch: None,
            ..
        }
    ));
    let renew = parse(&["renew", "188", "--pr=202"]).unwrap().action;
    assert_eq!(
        renew,
        LeaseAction::Renew {
            key: Some(LeaseKey::parse("188").unwrap()),
            link: Link {
                branch: None,
                pr: Some(202)
            }
        }
    );
}

/// NeoTech/agent-swarm#425: the job that drives a pull request holds `file:pr/<N>` with its link.
#[test]
fn a_file_lease_names_its_pull_request() {
    let take = parse(&["take", "file:pr/123", "--pr", "123"])
        .unwrap()
        .action;
    assert_eq!(
        take,
        LeaseAction::Take {
            key: LeaseKey::parse("file:pr/123").unwrap(),
            kind: "file",
            modules: Vec::new(),
            pr: Some(123),
            branch: None,
        }
    );
    let renew = parse(&["renew", "file:pr/123", "--pr", "123"])
        .unwrap()
        .action;
    assert_eq!(
        renew,
        LeaseAction::Renew {
            key: Some(LeaseKey::parse("file:pr/123").unwrap()),
            link: Link {
                branch: None,
                pr: Some(123)
            }
        }
    );
}

#[test]
fn the_branch_rule_is_the_rule_of_the_broker() {
    for good in ["main", "issue/188-link", "a", "v1.2_x", &"x".repeat(200)] {
        assert_eq!(parse_branch(good).as_deref(), Some(good), "{good}");
    }
    for bad in [
        "",
        "-x",
        ".x",
        "/x",
        "a..b",
        "a//b",
        "a b",
        "a\\b",
        "a\nb",
        "é",
        &"x".repeat(201),
    ] {
        assert_eq!(parse_branch(bad), None, "{bad:?}");
    }
}
