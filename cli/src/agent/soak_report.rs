//! The report of `coor agent soak` (NeoTech/agent-swarm#328): the text of one [`Soak`] check, with the `PASS` or `FAIL` line last.

use super::soak::Soak;

/// RFC 3339 text of a time.
pub fn time(seconds: i64) -> String {
    jiff::Timestamp::from_second(seconds)
        .map(|t| t.strftime("%Y-%m-%dT%H:%M:%SZ").to_string())
        .unwrap_or_else(|_| seconds.to_string())
}

/// `3h 07m`.
pub fn span(seconds: i64) -> String {
    let minutes = seconds.max(0) / 60;
    format!("{}h {:02}m", minutes / 60, minutes % 60)
}

/// `1 problem`, `2 problems`: a count and a noun in the correct number.
/// The plural adds `s`, so use it only for nouns with a regular plural.
pub fn count(n: usize, noun: &str) -> String {
    if n == 1 {
        format!("1 {noun}")
    } else {
        format!("{n} {noun}s")
    }
}

/// The report of the check. The last line is `PASS: ...` or `FAIL: ...`.
pub fn report(name: &str, hours: u64, soak: &Soak) -> String {
    let mut text = format!(
        "agent {name}: soak check of {hours} h, {} to {}\n",
        time(soak.from),
        time(soak.to)
    );
    match (soak.first, soak.last) {
        (Some(first), Some(last)) => text.push_str(&format!(
            "loop.log: records from {} to {}; longest silence in the window {}\n",
            time(first),
            time(last),
            span(soak.silence)
        )),
        _ => text.push_str("loop.log: no record\n"),
    }
    text.push_str(&format!(
        "loop starts in the window: {} ({} by the service after an error or a crash)\n",
        soak.starts, soak.restarts
    ));
    let tools = if soak.tools.is_empty() {
        "-".to_string()
    } else {
        soak.tools.iter().cloned().collect::<Vec<_>>().join(", ")
    };
    text.push_str(&format!(
        "sessions in the window: {} (tool {tools}), {} with RESULT: DONE\n",
        soak.sessions, soak.done
    ));
    if !soak.models.is_empty() {
        // `-` in sessions.tsv is the default model of the tool (#468).
        let models: Vec<String> = soak
            .models
            .iter()
            .map(|(model, n)| {
                let name = if model == "-" {
                    "(tool default)"
                } else {
                    model
                };
                format!("{name} {}", count(*n, "session"))
            })
            .collect();
        text.push_str(&format!("models in the window: {}\n", models.join(", ")));
    }
    for problem in &soak.problems {
        text.push_str(&format!("problem: {problem}\n"));
    }
    if soak.problems.is_empty() {
        text.push_str(&format!(
            "PASS: agent {name} ran {hours} h with no manual step\n"
        ));
    } else {
        text.push_str(&format!(
            "FAIL: agent {name}: {}\n",
            count(soak.problems.len(), "problem")
        ));
    }
    text
}

#[cfg(test)]
mod tests {
    // AGENTS.md permits unwrap, expect and panic in tests.
    use super::*;

    #[test]
    fn a_count_of_one_is_singular_and_other_counts_are_plural() {
        assert_eq!(count(0, "problem"), "0 problems");
        assert_eq!(count(1, "problem"), "1 problem");
        assert_eq!(count(2, "agent"), "2 agents");
    }

    /// #468: the report shows the model of each session of the window.
    #[test]
    fn the_report_counts_the_sessions_of_each_model() {
        use super::super::soak::{judge, parse_sessions};
        let text = "20270115T080000Z\tclaude\tqwen4\t0\t60\tRESULT: DONE a\n\
                    20270115T080100Z\tclaude\tqwen4\t0\t60\tRESULT: IDLE\n\
                    20270115T080200Z\tclaude\t-\t0\t60\tRESULT: IDLE\n\
                    20270115T080300Z\tclaude\n";
        let sessions = parse_sessions(text);
        assert_eq!(sessions[0].model, "qwen4");
        assert_eq!(sessions[2].model, "-");
        // An older line with no model field counts as the tool default.
        assert_eq!(sessions[3].model, "-");
        let from = sessions[0].at - 60;
        let soak = judge(&[], &sessions, false, from, sessions[3].at + 60);
        assert_eq!(soak.sessions, 4);
        let text = report("bot", 24, &soak);
        assert!(
            text.contains("models in the window: (tool default) 2 sessions, qwen4 2 sessions\n"),
            "{text}"
        );
        let none = report("bot", 24, &Soak::default());
        assert!(!none.contains("models in the window"), "{none}");
    }

    #[test]
    fn one_problem_of_one_agent_is_singular() {
        let soak = Soak {
            problems: vec!["x".into()],
            ..Soak::default()
        };
        let text = report("bot", 24, &soak);
        assert!(text.ends_with("FAIL: agent bot: 1 problem\n"), "{text}");
        let two = Soak {
            problems: vec!["x".into(), "y".into()],
            ..Soak::default()
        };
        let text = report("bot", 24, &two);
        assert!(text.ends_with("FAIL: agent bot: 2 problems\n"), "{text}");
    }
}
