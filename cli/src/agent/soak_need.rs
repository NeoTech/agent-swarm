//! The summary of `coor agent soak` for several agents and `--need-tool` (NeoTech/agent-swarm#328, "Done means": one Codex agent and one Claude agent); it reads the [`Soak`] results of soak.rs.

use super::soak::Soak;
use super::soak_report::count;

/// The problems of the summary: one for each needed tool that no passing
/// agent used alone in the window. An agent counts for a tool only when it
/// passed and each of its sessions in the window used that tool, so that one
/// agent cannot count for two tools.
pub fn missing_tools(results: &[(String, Soak)], need_tools: &[String]) -> Vec<String> {
    need_tools
        .iter()
        .filter(|tool| {
            !results.iter().any(|(_, soak)| {
                soak.problems.is_empty()
                    && soak.tools.len() == 1
                    && soak.tools.contains(tool.as_str())
            })
        })
        .map(|tool| format!("no agent that passed used only the tool {tool} in the window"))
        .collect()
}

/// The summary text after the reports of each agent. The last line is
/// `PASS: ...` or `FAIL: ...`. The answer is also true for PASS.
pub fn summary(results: &[(String, Soak)], need_tools: &[String], hours: u64) -> (String, bool) {
    let failed: Vec<&str> = results
        .iter()
        .filter(|(_, soak)| !soak.problems.is_empty())
        .map(|(name, _)| name.as_str())
        .collect();
    let missing = missing_tools(results, need_tools);
    let mut text = String::from("summary:\n");
    for name in &failed {
        text.push_str(&format!("problem: agent {name} did not pass\n"));
    }
    for problem in &missing {
        text.push_str(&format!("problem: {problem}\n"));
    }
    let tools = if need_tools.is_empty() {
        String::new()
    } else {
        format!(", needed tools {}", need_tools.join(", "))
    };
    let pass = failed.is_empty() && missing.is_empty();
    if pass {
        text.push_str(&format!(
            "PASS: {} ran {hours} h with no manual step{tools}\n",
            count(results.len(), "agent")
        ));
    } else {
        text.push_str(&format!(
            "FAIL: {} in the summary{tools}\n",
            count(failed.len() + missing.len(), "problem")
        ));
    }
    (text, pass)
}

#[cfg(test)]
mod tests {
    // AGENTS.md permits unwrap, expect and panic in tests.
    use super::*;

    fn agent(name: &str, tools: &[&str], pass: bool) -> (String, Soak) {
        let soak = Soak {
            tools: tools.iter().map(|t| t.to_string()).collect(),
            problems: if pass { Vec::new() } else { vec!["x".into()] },
            ..Soak::default()
        };
        (name.into(), soak)
    }

    fn need(tools: &[&str]) -> Vec<String> {
        tools.iter().map(|t| t.to_string()).collect()
    }

    #[test]
    fn one_passing_agent_for_each_needed_tool_passes() {
        let results = [
            agent("cx", &["codex"], true),
            agent("cl", &["claude"], true),
        ];
        let (text, pass) = summary(&results, &need(&["codex", "claude"]), 24);
        assert!(pass, "{text}");
        assert!(
            text.ends_with(
                "PASS: 2 agents ran 24 h with no manual step, needed tools codex, claude\n"
            ),
            "{text}"
        );
        assert!(!text.contains("problem:"), "{text}");
    }

    #[test]
    fn a_needed_tool_with_no_agent_fails() {
        let results = [
            agent("cx", &["codex"], true),
            agent("cx2", &["codex"], true),
        ];
        let (text, pass) = summary(&results, &need(&["codex", "claude"]), 24);
        assert!(!pass);
        assert!(
            text.contains("problem: no agent that passed used only the tool claude"),
            "{text}"
        );
        assert!(!text.contains("tool codex in"), "{text}");
        assert!(text.ends_with("FAIL: 1 problem in the summary, needed tools codex, claude\n"));
    }

    #[test]
    fn an_agent_that_failed_does_not_count_for_its_tool() {
        let results = [
            agent("cx", &["codex"], true),
            agent("cl", &["claude"], false),
        ];
        let (text, pass) = summary(&results, &need(&["codex", "claude"]), 24);
        assert!(!pass);
        assert!(text.contains("problem: agent cl did not pass\n"), "{text}");
        assert!(text.contains("only the tool claude"), "{text}");
    }

    #[test]
    fn an_agent_with_two_tools_counts_for_none() {
        let results = [agent("mix", &["claude", "codex"], true)];
        assert_eq!(
            missing_tools(&results, &need(&["codex", "claude"])).len(),
            2
        );
        // With no needed tool, a passing agent with two tools passes.
        let (text, pass) = summary(&results, &[], 24);
        assert!(pass, "{text}");
        assert!(text.ends_with("PASS: 1 agent ran 24 h with no manual step\n"));
    }

    #[test]
    fn a_failed_agent_fails_the_summary_with_no_needed_tool() {
        let results = [agent("a", &["codex"], true), agent("b", &["codex"], false)];
        let (text, pass) = summary(&results, &[], 6);
        assert!(!pass);
        assert!(text.ends_with("FAIL: 1 problem in the summary\n"), "{text}");
    }
}
