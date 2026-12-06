//! Tests of the channel notes of NeoTech/agent-swarm#338: the answer check, the text, the notes file and the admin arguments.

use super::*;

fn words(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| item.to_string()).collect()
}

#[test]
fn the_answer_is_checked_at_the_edge() {
    let notes = parse(&json!({"text": "Read AGENTS.md.\n\tRule 2", "agent_pattern": "<login>-<host>", "updated_at": null})).unwrap();
    assert_eq!(notes.pattern.as_deref(), Some("<login>-<host>"));
    assert_eq!(
        parse(&json!({"text": "", "agent_pattern": null})).unwrap(),
        Notes::default()
    );
    for bad in [
        json!({"text": "\u{1b}[31mred", "agent_pattern": null}),
        json!({"text": "a\rb", "agent_pattern": null}),
        json!({"text": "x".repeat(MAX_NOTES_BYTES + 1), "agent_pattern": null}),
        json!({"text": "ok", "agent_pattern": "<a><b>"}),
        json!({"text": "ok", "agent_pattern": 7}),
        json!({"agent_pattern": null}),
    ] {
        assert!(matches!(parse(&bad), Err(CoorError::Protocol(_))), "{bad}");
    }
}

#[test]
fn empty_notes_print_nothing_and_change_no_behaviour() {
    assert_eq!(render(&Notes::default()), "");
    assert_eq!(shown(&Notes::default()), "The channel has no notes.\n");
    assert_eq!(mismatch(&Notes::default(), "anything-goes"), None);
    let text = Notes {
        text: "Rules: AGENTS.md\n".into(),
        pattern: None,
    };
    assert_eq!(
        render(&text),
        "Channel notes (set by the channel admin; run coor notes to read them again):\nRules: AGENTS.md\n"
    );
    assert_eq!(mismatch(&text, "anything-goes"), None);
}

#[test]
fn doctor_names_the_pattern_when_the_id_does_not_match() {
    let notes = Notes {
        text: String::new(),
        pattern: Some("<login>-<host>-<tool>".into()),
    };
    assert!(render(&notes).ends_with("Agent id pattern: <login>-<host>-<tool>\n"));
    assert_eq!(mismatch(&notes, "gh-12.mk-m5-claude"), None);
    assert_eq!(mismatch(&notes, "mk-m5-claude"), None);
    for agent in ["gh-12.worker-1", "gh-12", "worker-1"] {
        let line = mismatch(&notes, agent).unwrap();
        assert!(
            line.contains(agent) && line.contains("<login>-<host>-<tool>"),
            "{line}"
        );
    }
}

#[test]
fn the_notes_file_is_utf8_bounded_and_lf() {
    let dir = std::env::temp_dir().join(format!("coor-notes-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("notes.md");
    std::fs::write(&path, "Line 1\r\nLine 2\r\n\r\n").unwrap();
    assert_eq!(read_file(&path).unwrap(), "Line 1\nLine 2");
    std::fs::write(&path, "x".repeat(MAX_NOTES_BYTES + 1)).unwrap();
    assert!(matches!(read_file(&path), Err(CoorError::Usage(_))));
    std::fs::write(&path, [0xff, 0xfe]).unwrap();
    assert!(matches!(read_file(&path), Err(CoorError::Usage(_))));
    std::fs::write(&path, "bell \u{7}").unwrap();
    assert!(matches!(read_file(&path), Err(CoorError::Usage(_))));
    // A huge file is not read whole.
    std::fs::write(&path, "y".repeat(1 << 20)).unwrap();
    assert!(matches!(read_file(&path), Err(CoorError::Usage(_))));
    assert!(matches!(
        read_file(&dir.join("missing.md")),
        Err(CoorError::Io(_))
    ));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn admin_arguments() {
    assert_eq!(
        parse_admin(&words(&[
            "set",
            "--file",
            "n.md",
            "--agent-pattern",
            "<login>-<tool>"
        ]))
        .unwrap()
        .unwrap()
        .0,
        AdminAction::Set {
            file: "n.md".into(),
            pattern: Some("<login>-<tool>".into())
        }
    );
    assert_eq!(
        parse_admin(&words(&["show"])).unwrap().unwrap().0,
        AdminAction::Show
    );
    assert_eq!(
        parse_admin(&words(&["clear"])).unwrap().unwrap().0,
        AdminAction::Clear
    );
    assert!(parse_admin(&words(&[])).unwrap().is_none());
    assert!(parse_admin(&words(&["--help"])).unwrap().is_none());
    for bad in [
        vec!["set"],
        vec!["set", "--agent-pattern", "<a>"],
        vec!["set", "--file", "a", "--file", "b"],
        vec!["set", "--file", "a", "--agent-pattern", "<a><b>"],
        vec!["show", "--file", "a"],
        vec!["clear", "extra"],
        vec!["drop"],
        vec!["show", "--bogus"],
    ] {
        assert!(
            matches!(parse_admin(&words(&bad)), Err(CoorError::Usage(_))),
            "{bad:?}"
        );
    }
    assert!(settings_only(&words(&["--help"]), "notes")
        .unwrap()
        .is_none());
    assert!(settings_only(&words(&["extra"]), "notes").is_err());
}

/// The case of `repo_option_tests`: `coor notes` and `coor admin notes show`
/// refuse a token-shaped `--channel` before any call (#251). Both forms run;
/// the first error is the answer.
#[allow(clippy::type_complexity)]
pub(crate) fn repo_option_case() -> (
    &'static str,
    Box<dyn Fn(&dyn Fn(&str) -> Option<String>, &str) -> Result<(), CoorError>>,
) {
    let check = |e: &dyn Fn(&str) -> Option<String>, v: &str| {
        let shown = run(&words(&["--channel", v]), e).map(|_| ());
        let admin = crate::install::cloudflare_admin::run(
            &words(&["notes", "show", "--channel", v]),
            e,
            &mut Vec::new(),
            &mut Vec::new(),
        );
        admin.and(shown)
    };
    ("notes.rs", Box::new(check))
}
