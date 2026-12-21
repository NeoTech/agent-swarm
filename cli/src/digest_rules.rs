//! The wait rules of `coor digest` as data (NeoTech/agent-swarm#351): reads a TOML v1.0 rules file; the built-in profile mirrors NeoTech/Camcraft docs/process/merge.md and the merge-ready skill, step 3.

use serde::Deserialize;

use crate::error::{one_line, CoorError};

/// The built-in profile (NeoTech/Camcraft).
pub const CAMCRAFT_RULES: &str = include_str!("../../schema/digest-camcraft.toml");
/// The format version that this build reads.
pub const RULES_VERSION: u32 = 1;
/// The path of the rules file in the target repository.
pub const REPO_RULES_PATH: &str = ".coor/digest.toml";
/// The largest rules file that coor reads.
pub const MAX_RULES_BYTES: usize = 64 * 1024;

/// The wait rules of one repository.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DigestRules {
    pub version: u32,
    /// The account whose `Maintainer:` line counts.
    pub maintainer: String,
    /// The decisions of a `Maintainer:` line that approve a merge of that
    /// head (the whole decision field, any case). A line with each other
    /// decision keeps the PR listed. Empty: no line hides a PR.
    #[serde(default)]
    pub merge_decisions: Vec<String>,
    #[serde(default)]
    pub wait_labels: Vec<String>,
    #[serde(default)]
    pub block_labels: Vec<String>,
    pub priorities: Vec<String>,
    /// The priority label that waits for the maintainer's word.
    pub p1: Option<String>,
    pub p1_reviews: u32,
    pub reviews: u32,
    #[serde(default)]
    pub safety_paths: Vec<String>,
    #[serde(default)]
    pub safety_words: Vec<String>,
    #[serde(default)]
    pub maintainer_paths: Vec<String>,
    pub process_marker: Option<String>,
    #[serde(default)]
    pub outside_waits: bool,
    /// Labels that skip a PR in `coor digest --help-wanted`.
    #[serde(default)]
    pub skip_labels: Vec<String>,
    /// Minimum idle hours before a conflicting or rework PR qualifies for
    /// takeover (default: 1 when unset).
    #[serde(default)]
    pub takeover_idle_min_hours: Option<u32>,
    /// Maximum idle hours for a takeover candidate (`None`: unbounded).
    #[serde(default)]
    pub takeover_idle_max_hours: Option<u32>,
    /// When true, only safety-floor PRs need an audit after review.
    #[serde(default)]
    pub audit_safety_only: bool,
}

/// Where the rules came from, for the head line of the digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RulesSource {
    BuiltIn,
    Repo,
    File(String),
}

impl RulesSource {
    pub fn label(&self) -> String {
        match self {
            RulesSource::BuiltIn => "built-in Camcraft profile".into(),
            RulesSource::Repo => format!("{REPO_RULES_PATH} of the repository"),
            RulesSource::File(path) => format!("file {}", one_line(path)),
        }
    }
}

/// Parse and check a rules file. `what` names it in an error.
pub fn parse(text: &str, what: &str) -> Result<DigestRules, CoorError> {
    if text.len() > MAX_RULES_BYTES {
        return Err(CoorError::Config(format!(
            "the digest rules ({what}) are larger than {MAX_RULES_BYTES} bytes"
        )));
    }
    let rules: DigestRules = toml::from_str(text).map_err(|err| {
        CoorError::Config(format!(
            "the digest rules ({what}) are not valid: {}",
            one_line(&err.to_string())
        ))
    })?;
    if rules.version != RULES_VERSION {
        return Err(CoorError::Config(format!(
            "the digest rules ({what}) have version {}; this coor reads version {RULES_VERSION}",
            rules.version
        )));
    }
    if rules.maintainer.trim().is_empty() {
        return Err(CoorError::Config(format!(
            "the digest rules ({what}) name no maintainer account"
        )));
    }
    if rules.reviews == 0 || rules.p1_reviews == 0 || rules.reviews > 9 || rules.p1_reviews > 9 {
        return Err(CoorError::Config(format!(
            "the digest rules ({what}) need reviews and p1_reviews from 1 to 9"
        )));
    }
    let empty = |list: &[String]| list.iter().any(|item| item.trim().is_empty());
    if empty(&rules.safety_paths)
        || empty(&rules.safety_words)
        || empty(&rules.maintainer_paths)
        || empty(&rules.priorities)
        || empty(&rules.merge_decisions)
        || empty(&rules.skip_labels)
    {
        return Err(CoorError::Config(format!(
            "the digest rules ({what}) have an empty path, word, label or decision"
        )));
    }
    if let (Some(min), Some(max)) = (rules.takeover_idle_min_hours, rules.takeover_idle_max_hours) {
        if min > max {
            return Err(CoorError::Config(format!(
                "the digest rules ({what}) have takeover_idle_min_hours ({min}) greater than takeover_idle_max_hours ({max})"
            )));
        }
    }
    Ok(rules)
}

/// Each built-in hold that a rules file drops, one note each: a safety
/// path or word, a maintainer path, a wait or block label that the profile
/// has and the file has not, a merge decision that the file adds, and a
/// weaker P1, review count, process or outside rule.
pub fn dropped_holds(rules: &DigestRules, profile: &DigestRules) -> Vec<String> {
    let mut out = Vec::new();
    let lists: [(&str, &[String], &[String]); 5] = [
        ("safety path", &profile.safety_paths, &rules.safety_paths),
        ("safety word", &profile.safety_words, &rules.safety_words),
        (
            "maintainer path",
            &profile.maintainer_paths,
            &rules.maintainer_paths,
        ),
        ("wait label", &profile.wait_labels, &rules.wait_labels),
        ("block label", &profile.block_labels, &rules.block_labels),
    ];
    for (what, built_in, file) in lists {
        for item in built_in {
            if !file.iter().any(|f| f.eq_ignore_ascii_case(item)) {
                out.push(format!(
                    "the rules drop the built-in {what} {}",
                    one_line(item)
                ));
            }
        }
    }
    for item in &rules.merge_decisions {
        if !profile
            .merge_decisions
            .iter()
            .any(|d| d.eq_ignore_ascii_case(item))
        {
            out.push(format!(
                "the rules add the merge decision \"{}\"",
                one_line(item)
            ));
        }
    }
    let weaker = [
        ("p1", rules.p1.is_none() && profile.p1.is_some()),
        ("reviews", rules.reviews < profile.reviews),
        ("p1_reviews", rules.p1_reviews < profile.p1_reviews),
        (
            "process_marker",
            rules.process_marker.is_none() && profile.process_marker.is_some(),
        ),
        (
            "outside_waits",
            !rules.outside_waits && profile.outside_waits,
        ),
    ];
    for (key, is_weaker) in weaker {
        if is_weaker {
            out.push(format!("the rules weaken the built-in {key}"));
        }
    }
    out
}

/// The built-in Camcraft profile.
pub fn camcraft() -> Result<DigestRules, CoorError> {
    parse(CAMCRAFT_RULES, "built-in profile")
}
