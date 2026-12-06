//! The startup prompt of `coor agent run` (NeoTech/agent-swarm#330): the marked section of the coor skill (`coor skill install`), from the skill file of the clone when it has the section, else from the skill built into coor.

use std::borrow::Cow;
use std::path::Path;

/// The marks around the prompt in SKILL.md.
pub const START: &str = "<!-- coor-agent-prompt -->";
pub const END: &str = "<!-- /coor-agent-prompt -->";

/// The longest prompt that the loop passes to a tool.
const MAX_PROMPT: usize = 16 * 1024;

/// The values of the placeholders.
pub struct Values<'a> {
    pub agent: &'a str,
    pub tool: &'a str,
    pub level: &'a str,
    pub inbox: &'a str,
    pub coor_home: &'a str,
    pub host_label: &'a str,
}

/// The text between the marks, trimmed. `None` without both marks.
pub fn section(text: &str) -> Option<&str> {
    let start = text.find(START)? + START.len();
    let end = start + text[start..].find(END)?;
    let body = text[start..end].trim();
    (!body.is_empty() && body.len() <= MAX_PROMPT).then_some(body)
}

/// The prompt template and where it came from.
pub fn template(clone: &Path) -> (String, String) {
    let file = clone
        .join(crate::skill::DEFAULT_FOLDER)
        .join(crate::skill::FILE_NAME);
    if let Ok(text) = std::fs::read_to_string(&file) {
        if let Some(body) = section(&text) {
            return (body.to_string(), file.display().to_string());
        }
    }
    let built_in: Cow<'static, str> = crate::skill::skill_text();
    let body = section(&built_in).unwrap_or(FALLBACK).to_string();
    (body, "the skill built into coor".into())
}

/// Used only when the built-in skill has no section (a broken build).
const FALLBACK: &str =
    "You are the headless agent {agent}. Follow AGENTS.md. Do one unit of work, then end. \
The last line of your answer is RESULT: DONE <what>, RESULT: IDLE <why> or RESULT: STOPPED <why>.";

/// Put the values into the template.
pub fn fill(template: &str, values: &Values) -> String {
    [
        ("{agent}", values.agent),
        ("{tool}", values.tool),
        ("{level}", values.level),
        ("{inbox}", values.inbox),
        ("{coor_home}", values.coor_home),
        ("{host_label}", values.host_label),
    ]
    .iter()
    .fold(template.to_string(), |text, (key, value)| {
        text.replace(key, value)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_skill_has_the_prompt_with_each_placeholder() {
        let text = crate::skill::skill_text();
        let body = section(&text).unwrap();
        for key in ["{agent}", "{tool}", "{level}", "{inbox}", "RESULT:"] {
            assert!(body.contains(key), "{key} not in the prompt");
        }
        let filled = fill(
            body,
            &Values {
                agent: "bot",
                tool: "codex",
                level: "full",
                inbox: "none",
                coor_home: "/a/coor",
                host_label: "h1",
            },
        );
        assert!(!filled.contains("{agent}") && filled.contains("bot"));
    }

    #[test]
    fn a_clone_can_replace_the_prompt() {
        let dir = std::env::temp_dir().join(format!("coor-prompt-{}", std::process::id()));
        let skill = dir.join(crate::skill::DEFAULT_FOLDER);
        std::fs::create_dir_all(&skill).unwrap();
        let (_, source) = template(&dir);
        assert_eq!(source, "the skill built into coor");
        std::fs::write(
            skill.join("SKILL.md"),
            format!("x\n{START}\nOwn prompt {{agent}}\n{END}\n"),
        )
        .unwrap();
        let (body, source) = template(&dir);
        assert_eq!(body, "Own prompt {agent}");
        assert!(source.ends_with("SKILL.md"));
        assert_eq!(section("no marks"), None);
        assert_eq!(section(&format!("{START}  {END}")), None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
