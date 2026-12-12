//! The `--tool` of `coor preflight` and the built-in usage profiles (NeoTech/agent-swarm#286): the CLI program that runs the agent, its environment markers and its usage command; format in docs/protocol.md, section 25.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::error::CoorError;
pub use crate::preflight_pace::PaceAction;
pub use crate::preflight_used_lines::UnknownAction;

/// The CLI program that the agent runs in. It is the program, not the model:
/// an agy session that runs a Claude model is `agy`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Claude,
    Agy,
    Codex,
    Grok,
}

impl Tool {
    pub const ALL: [Tool; 4] = [Tool::Claude, Tool::Agy, Tool::Codex, Tool::Grok];

    pub fn name(self) -> &'static str {
        match self {
            Tool::Claude => "claude",
            Tool::Agy => "agy",
            Tool::Codex => "codex",
            Tool::Grok => "grok",
        }
    }

    pub fn parse(text: &str) -> Option<Tool> {
        Tool::ALL.into_iter().find(|tool| tool.name() == text)
    }

    /// The config folder of the tool (#329): the environment variable that
    /// moves it, if the tool has one, and the folder under the home folder
    /// when that variable is not set. `coor agent init` writes it to agent.env.
    pub fn config_folder(self) -> (Option<&'static str>, &'static str) {
        match self {
            Tool::Claude => (Some("CLAUDE_CONFIG_DIR"), ".claude"),
            Tool::Codex => (Some("CODEX_HOME"), ".codex"),
            // No variable of grok and agy is known yet: edit TOOL_CONFIG_DIR.
            Tool::Grok => (None, ".grok"),
            Tool::Agy => (None, ".gemini"),
        }
    }

    /// The value of `--tool`.
    pub fn from_flag(text: &str) -> Result<Tool, CoorError> {
        Tool::parse(text).ok_or_else(|| {
            CoorError::Usage(format!(
                "unknown --tool {text}: use claude, agy, codex or grok"
            ))
        })
    }
}

/// How the usage command prints its numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Format {
    /// `<limit>: <n>% used · resets <time>` (the `claude -p /usage` form).
    UsedLines,
    /// `<pool><TAB><limit><TAB><n>%|disabled<TAB><RFC 3339 reset>`, the
    /// percent is the remaining part (the `agy usage` form).
    RemainingTabs,
}

/// The usage check of one tool, after the overrides of config.toml.
#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub tool: Tool,
    /// When set, the check does not run and this is the reason.
    pub skip: Option<String>,
    /// The program and its arguments. No shell.
    pub command: Vec<String>,
    /// Seconds.
    pub timeout: u64,
    /// At this used percent or more: `READY review-only`.
    pub review_percent: f64,
    /// At this used percent or more: `WAIT`.
    pub wait_percent: f64,
    /// The retry (seconds) when the output gives no reset time.
    pub retry: u64,
    /// Environment variables that show that this tool runs the process.
    pub markers: Vec<String>,
    pub format: Format,
    /// `used-lines`: the label starts of the lines to read, in any case.
    /// `remaining-tabs`: the limit names, each in the output for each chosen pool.
    pub limits: Vec<String>,
    /// `used-lines` only: the exact labels that must be in the output, else WAIT.
    pub required: Vec<String>,
    /// `used-lines` only: the result of a layout that coor cannot read (#435).
    pub unknown_action: UnknownAction,
    /// `remaining-tabs` only: pool name -> words of the model names in the pool.
    pub pools: BTreeMap<String, Vec<String>>,
    /// `remaining-tabs` only: the pool to check without `--model`. `None`: each pool.
    pub default_pool: Option<String>,
    /// Percent points over the weekly pace line (#385). `None`: no pace check.
    pub pace_margin: Option<f64>,
    /// What a weekly limit over `pace line + pace_margin` gives.
    pub pace_action: PaceAction,
}

fn words(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

/// The built-in profile of a tool.
pub fn builtin(tool: Tool) -> Profile {
    let base = Profile {
        tool,
        skip: None,
        command: Vec::new(),
        timeout: 30,
        review_percent: 85.0,
        wait_percent: 95.0,
        retry: 600,
        markers: Vec::new(),
        format: Format::UsedLines,
        limits: Vec::new(),
        required: Vec::new(),
        unknown_action: UnknownAction::Full,
        pools: BTreeMap::new(),
        default_pool: None,
        pace_margin: None,
        pace_action: PaceAction::ReviewOnly,
    };
    match tool {
        // `claude -p /usage` is headless and makes no model call (about 2 s).
        Tool::Claude => Profile {
            command: words(&["claude", "-p", "/usage"]),
            markers: words(&["CLAUDECODE"]),
            // Each session, week and model week line such as `Current week
            // (Fable)`; the worst one decides. No line is required: the
            // layout differs between logins (#435).
            limits: words(&["Current session", "Current week", "Session", "Week"]),
            ..base
        },
        // `agy usage` is headless and makes no model call (about 1 s). It
        // gives the remaining percent of each model pool. No environment
        // marker of agy is known yet: give `--tool agy` or set `markers`.
        // Without `--model` agy runs a Gemini model, so the Gemini pool counts.
        Tool::Agy => Profile {
            command: words(&["agy", "usage"]),
            format: Format::RemainingTabs,
            limits: words(&["Five Hour Limit Remaining", "Weekly Limit Remaining"]),
            pools: BTreeMap::from([
                ("Gemini Models".to_string(), words(&["gemini"])),
                (
                    "Claude and GPT models".to_string(),
                    words(&["claude", "gpt", "opus", "sonnet", "haiku"]),
                ),
            ]),
            default_pool: Some("Gemini Models".to_string()),
            ..base
        },
        // Codex prints no usage outside a session. Its session files have
        // `rate_limits`, but only from the last session, and a new login has
        // none: too old to use as a gate.
        Tool::Codex => Profile {
            skip: Some("codex has no usage command".into()),
            markers: words(&["CODEX_SANDBOX", "CODEX_THREAD_ID"]),
            ..base
        },
        // `grok usage` refuses outside its TUI and `grok -p /usage` calls the
        // model. The only other source is a billing endpoint that needs the
        // grok credential, and coor must not read the credential of a
        // different program.
        Tool::Grok => Profile {
            skip: Some("grok usage is not headless yet".into()),
            ..base
        },
    }
}

/// The overrides of one profile in `[preflight.usage.<tool>]`. Each field is optional.
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Patch {
    /// An empty text runs the check again for a skipped tool (with `command`).
    pub skip: Option<String>,
    pub command: Option<Vec<String>>,
    pub timeout: Option<u64>,
    pub review_percent: Option<f64>,
    pub wait_percent: Option<f64>,
    pub retry: Option<u64>,
    pub markers: Option<Vec<String>>,
    pub format: Option<Format>,
    pub limits: Option<Vec<String>>,
    pub required: Option<Vec<String>>,
    pub unknown_action: Option<UnknownAction>,
    pub pools: Option<BTreeMap<String, Vec<String>>>,
    /// An empty text checks each pool without `--model`.
    pub default_pool: Option<String>,
    /// Absent: no pace check (#385).
    pub pace_margin: Option<f64>,
    pub pace_action: Option<PaceAction>,
}

/// The `[preflight.usage]` table of config.toml.
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct UsageTable {
    #[serde(default)]
    pub claude: Patch,
    #[serde(default)]
    pub agy: Patch,
    #[serde(default)]
    pub codex: Patch,
    #[serde(default)]
    pub grok: Patch,
}

impl UsageTable {
    /// Refuse a profile that could turn the gate off or panic (review of
    /// #286): a percent that is not a number from 0 to 100, a review limit
    /// above the wait limit, a timeout outside 1 to 3600 s.
    pub fn check(&self) -> Result<(), String> {
        for tool in Tool::ALL {
            let p = self.profile(tool);
            let name = tool.name();
            let fine = |n: f64| n.is_finite() && (0.0..=100.0).contains(&n);
            if !fine(p.review_percent) || !fine(p.wait_percent) {
                return Err(format!("{name}: a percent must be a number from 0 to 100"));
            }
            if p.review_percent > p.wait_percent {
                return Err(format!("{name}: review_percent is above wait_percent"));
            }
            if p.pace_margin.is_some_and(|m| !fine(m)) {
                return Err(format!(
                    "{name}: pace_margin must be a number from 0 to 100"
                ));
            }
            let patch = self.patch(tool);
            if patch.pace_action.is_some() && patch.pace_margin.is_none() {
                return Err(format!("{name}: pace_action needs pace_margin"));
            }
            if patch.unknown_action.is_some() && p.format != Format::UsedLines {
                return Err(format!("{name}: unknown_action needs format used-lines"));
            }
            if !(1..=3600).contains(&p.timeout) {
                return Err(format!("{name}: timeout must be 1 to 3600 seconds"));
            }
        }
        Ok(())
    }

    /// The profile of a tool: the built-in one with the overrides.
    pub fn profile(&self, tool: Tool) -> Profile {
        let mut profile = builtin(tool);
        let patch = self.patch(tool).clone();
        if let Some(skip) = patch.skip {
            profile.skip = Some(skip).filter(|s| !s.trim().is_empty());
        }
        profile.command = patch.command.unwrap_or(profile.command);
        profile.timeout = patch.timeout.unwrap_or(profile.timeout);
        profile.review_percent = patch.review_percent.unwrap_or(profile.review_percent);
        profile.wait_percent = patch.wait_percent.unwrap_or(profile.wait_percent);
        profile.retry = patch.retry.unwrap_or(profile.retry);
        profile.markers = patch.markers.unwrap_or(profile.markers);
        profile.format = patch.format.unwrap_or(profile.format);
        profile.limits = patch.limits.unwrap_or(profile.limits);
        profile.required = patch.required.unwrap_or(profile.required);
        profile.unknown_action = patch.unknown_action.unwrap_or(profile.unknown_action);
        profile.pools = patch.pools.unwrap_or(profile.pools);
        if let Some(pool) = patch.default_pool {
            profile.default_pool = Some(pool).filter(|s| !s.trim().is_empty());
        }
        profile.pace_margin = patch.pace_margin.or(profile.pace_margin);
        profile.pace_action = patch.pace_action.unwrap_or(profile.pace_action);
        profile
    }

    fn patch(&self, tool: Tool) -> &Patch {
        match tool {
            Tool::Claude => &self.claude,
            Tool::Agy => &self.agy,
            Tool::Codex => &self.codex,
            Tool::Grok => &self.grok,
        }
    }
}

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
