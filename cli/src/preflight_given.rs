//! The tool that a `coor preflight` run was given and its check against the environment markers (NeoTech/agent-swarm#286, #358); format in docs/protocol.md, section 25.

use crate::error::CoorError;
use crate::preflight_tool::{Tool, UsageTable};

/// The tool of the agent that owns this COOR_HOME (#358): the `TOOL` of the
/// agent.env next to the `coor` folder. A bare `coor preflight` of a grok
/// session must not fall back to claude. `None`: no agent.env or no `TOOL`.
pub fn agent_env_tool(home: &std::path::Path) -> Result<Option<Tool>, CoorError> {
    use crate::agent::env_file::{AgentEnv, TOOL};
    use crate::agent::layout::{COOR_DIR, ENV_FILE};
    let root = match (home.file_name(), home.parent()) {
        (Some(name), Some(root)) if name == COOR_DIR => root,
        _ => return Ok(None),
    };
    let Some(env) = AgentEnv::read(&root.join(ENV_FILE))? else {
        return Ok(None);
    };
    match env.get(TOOL) {
        None | Some("") => Ok(None),
        Some(text) => Tool::from_flag(text)
            .map(Some)
            .map_err(|_| CoorError::Config(format!("{ENV_FILE}: TOOL={text} is not a known tool"))),
    }
}

/// The tool that the run was given, and where from (#358): a mismatch WAIT
/// names the origin that the user gave.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Given {
    /// `--tool <x>`.
    Flag(Tool),
    /// `TOOL=<x>` in the agent.env of this agent.
    AgentEnv(Tool),
}

impl Given {
    pub fn tool(self) -> Tool {
        match self {
            Given::Flag(tool) | Given::AgentEnv(tool) => tool,
        }
    }

    /// The origin for a reason: `--tool grok` or `agent.env TOOL=grok`.
    pub fn label(self) -> String {
        match self {
            Given::Flag(tool) => format!("--tool {}", tool.name()),
            Given::AgentEnv(tool) => {
                format!("{} TOOL={}", crate::agent::layout::ENV_FILE, tool.name())
            }
        }
    }
}

/// `--tool`, else the `TOOL` of the agent.env of this agent (#358).
pub fn flag_or_agent_env(
    flag: Option<Tool>,
    home: &std::path::Path,
) -> Result<Option<Given>, CoorError> {
    match flag {
        Some(tool) => Ok(Some(Given::Flag(tool))),
        None => Ok(agent_env_tool(home)?.map(Given::AgentEnv)),
    }
}

/// The tool of this run. The environment markers win over the default
/// `claude`; a `--tool` that the markers contradict is an error (a WAIT
/// reason). Several tools in the markers need `--tool`.
pub fn resolve(
    flag: Option<Tool>,
    table: &UsageTable,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<Tool, String> {
    resolve_given(flag.map(Given::Flag), table, env)
}

/// [`resolve`] with the origin of the given tool.
pub fn resolve_given(
    given: Option<Given>,
    table: &UsageTable,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<Tool, String> {
    let shown: Vec<Tool> = Tool::ALL
        .into_iter()
        .filter(|tool| {
            table
                .profile(*tool)
                .markers
                .iter()
                .any(|name| env(name).is_some_and(|value| !value.is_empty()))
        })
        .collect();
    let names = || {
        shown
            .iter()
            .map(|tool| tool.name())
            .collect::<Vec<_>>()
            .join(" and ")
    };
    match (given, shown.as_slice()) {
        (Some(given), []) => Ok(given.tool()),
        (Some(given), _) if shown.contains(&given.tool()) => Ok(given.tool()),
        (Some(given), _) => Err(format!(
            "tool mismatch: {}, the environment shows {}",
            given.label(),
            names()
        )),
        (None, []) => Ok(Tool::Claude),
        (None, [tool]) => Ok(*tool),
        (None, _) => Err(format!(
            "tool unclear: the environment shows {}; give --tool",
            names()
        )),
    }
}
