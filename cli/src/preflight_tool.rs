//! The `--tool` of `coor preflight` and the built-in usage profiles (NeoTech/agent-swarm#286): the CLI program that runs the agent, its environment markers and its usage command; format in docs/protocol.md, section 25.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::error::CoorError;
pub use crate::preflight_given::{
    agent_env_tool, flag_or_agent_env, resolve, resolve_given, Given,
};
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
    /// No command: the newest `rate_limits` line of the newest Codex session
    /// file under `path` (#506).
    CodexSessions,
    /// The JSON `{"ok": true, "pct": N, "reset": "<time>", "at": "<time>"}` of
    /// the grok reader (#506): the file at `path`, or the stdout of `command`
    /// when the profile sets one.
    UsageJson,
}

impl Format {
    /// The format reads a file, not the output of a command (#506).
    pub fn reads_file(self) -> bool {
        matches!(self, Format::CodexSessions | Format::UsageJson)
    }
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
    /// `used-lines` and the file formats: the result of usage that coor
    /// cannot read (#435), or of a file that is missing, too large or stale (#506).
    pub unknown_action: UnknownAction,
    /// The file formats only (#506): the session folder (`codex-sessions`) or
    /// the JSON file (`usage-json`). `None`: the default of the tool.
    pub path: Option<String>,
    /// The file formats only: seconds after which a reading is stale.
    pub max_age: u64,
    /// The file formats only: the most bytes that coor reads.
    pub max_bytes: u64,
    /// `remaining-tabs` only: pool name -> words of the model names in the pool.
    pub pools: BTreeMap<String, Vec<String>>,
    /// `remaining-tabs` only: the pool to check without `--model`. `None`: each pool.
    pub default_pool: Option<String>,
    /// Percent points over the weekly pace line (#385). `None`: no pace check.
    pub pace_margin: Option<f64>,
    /// What a weekly limit over `pace line + pace_margin` gives.
    pub pace_action: PaceAction,
}

/// The most bytes that a file profile can read: 64 MiB.
pub const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// The `max_age` and `max_bytes` of a file format whose profile does not set them.
fn file_defaults(format: Format) -> (u64, u64) {
    match format {
        Format::CodexSessions => (7 * 86_400, 4 * 1024 * 1024),
        _ => (2 * 3600, 64 * 1024),
    }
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
        path: None,
        max_age: 0,
        max_bytes: 0,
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
        // Codex prints no usage outside a session, but each session file
        // holds `rate_limits` lines (#506): read the newest one. A missing or
        // stale reading is usage unknown, and the default is a WAIT.
        Tool::Codex => Profile {
            markers: words(&["CODEX_SANDBOX", "CODEX_THREAD_ID"]),
            format: Format::CodexSessions,
            unknown_action: UnknownAction::Wait,
            max_age: 7 * 86_400,
            max_bytes: 4 * 1024 * 1024,
            ..base
        },
        // grok shows its usage only in its TUI, and coor must not read the
        // credential of a different program (#506): an operator tool writes
        // a small JSON file. A missing or stale file is usage unknown (WAIT).
        Tool::Grok => Profile {
            format: Format::UsageJson,
            unknown_action: UnknownAction::Wait,
            max_age: 2 * 3600,
            max_bytes: 64 * 1024,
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
    /// The file formats only (#506). `~/` is the home folder.
    pub path: Option<String>,
    pub max_age: Option<u64>,
    pub max_bytes: Option<u64>,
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
            if patch.unknown_action.is_some() && p.format == Format::RemainingTabs {
                return Err(format!(
                    "{name}: unknown_action needs format used-lines, codex-sessions or usage-json"
                ));
            }
            let file_keys = [
                patch.path.is_some(),
                patch.max_age.is_some(),
                patch.max_bytes.is_some(),
            ];
            if file_keys.contains(&true) && !p.format.reads_file() {
                return Err(format!(
                    "{name}: path, max_age and max_bytes need format codex-sessions or usage-json"
                ));
            }
            if patch.command.is_some() && p.format == Format::CodexSessions {
                return Err(format!("{name}: format codex-sessions takes no command"));
            }
            if patch.command.is_some() && patch.path.is_some() && p.format == Format::UsageJson {
                return Err(format!(
                    "{name}: usage-json takes path or command, not both"
                ));
            }
            if p.format.reads_file() {
                if p.max_age == 0 {
                    return Err(format!("{name}: max_age must be 1 second or more"));
                }
                if !(1..=MAX_FILE_BYTES).contains(&p.max_bytes) {
                    return Err(format!("{name}: max_bytes must be 1 to {MAX_FILE_BYTES}"));
                }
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
        profile.command = match patch.command {
            Some(command) => command,
            // A file format runs only a command that the profile sets (#506).
            None if profile.format.reads_file() || patch.format.is_some_and(Format::reads_file) => {
                Vec::new()
            }
            None => profile.command,
        };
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
        if let Some(path) = patch.path {
            profile.path = Some(path).filter(|s| !s.trim().is_empty());
        }
        let (age_set, bytes_set) = (patch.max_age.is_some(), patch.max_bytes.is_some());
        profile.max_age = patch.max_age.unwrap_or(profile.max_age);
        profile.max_bytes = patch.max_bytes.unwrap_or(profile.max_bytes);
        if profile.format.reads_file() {
            // A profile switched to a file format gets the file defaults.
            let file = file_defaults(profile.format);
            if profile.max_age == 0 && !age_set {
                profile.max_age = file.0;
            }
            if profile.max_bytes == 0 && !bytes_set {
                profile.max_bytes = file.1;
            }
        }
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
