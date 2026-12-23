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
    /// Labels of the release list (#588). A PR with one, or that links an
    /// open issue with one, comes before the priority order of
    /// `coor digest --help-wanted`.
    #[serde(default)]
    pub release_labels: Vec<String>,
    /// When true, only safety-floor PRs need an audit after review.
    #[serde(default)]
    pub audit_safety_only: bool,
    /// When true, `--help-wanted` reads a review record of an account
    /// without push access as the record of a collaborator (#601).
    #[serde(default)]
    pub outside_reviews: bool,
    /// When true, in `--help-wanted` a counted review that is older than a
    /// failed audit of the same head does not count (#601).
    #[serde(default)]
    pub failed_audit_voids_review: bool,
    /// When true, in `--help-wanted` a review counts only when the vendor
    /// of its `Agent:` line is known and differs from the vendor of the
    /// writer (#622).
    #[serde(default)]
    pub other_vendor_reviews: bool,
    /// With `other_vendor_reviews`: the hours after the newer of the
    /// opening and the last commit of a PR from which a review of the
    /// writer's vendor counts too (#622). `None`: never.
    #[serde(default)]
    pub other_vendor_wait_hours: Option<u32>,
    /// The data of `coor digest --riders` (#535). Without this table the
    /// rules cannot answer `--riders`.
    #[serde(default)]
    pub riders: Option<RiderRules>,
}

/// The data of `coor digest --riders` (NeoTech/agent-swarm#535): the parts
/// of merge loop conditions 3 to 5 and of the train rules that the wait
/// rules do not have.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RiderRules {
    /// The base branch of a train. A PR with a different base does not ride.
    pub base: String,
    /// The word that makes a PR body the body of a stacked PR (`stacked`).
    /// The first `#<number>` after it on the same line is the parent.
    pub stacked_marker: Option<String>,
    /// The title text of an open issue that says that the base is red.
    pub red_main_title: Option<String>,
    /// Hold labels that only the maintainer account removes.
    #[serde(default)]
    pub maintainer_removes: Vec<String>,
    /// Hold labels that their setter or the maintainer removes.
    #[serde(default)]
    pub setter_removes: Vec<String>,
    /// The name of the audit marker (`<!-- <name>: <full head> -->`).
    pub audit_marker: String,
    /// The workflow file whose green run on a head is a quick gate record.
    pub gate_workflow: Option<String>,
    /// The command that a quick gate record line names.
    pub gate_command: Option<String>,
    #[serde(default)]
    pub gate_green_words: Vec<String>,
    #[serde(default)]
    pub gate_red_words: Vec<String>,
    /// Words of a plan, not of a result. A line with one is not a record.
    #[serde(default)]
    pub gate_intent_words: Vec<String>,
    /// A changed path with one of these prefixes is under the safety floor:
    /// the PR needs a review audit of its head.
    #[serde(default)]
    pub audit_paths: Vec<String>,
    /// A changed path with one of these texts waits for the maintainer.
    #[serde(default)]
    pub word_paths: Vec<String>,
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
        || empty(&rules.release_labels)
    {
        return Err(CoorError::Config(format!(
            "the digest rules ({what}) have an empty path, word, label or decision"
        )));
    }
    if let Some(riders) = &rules.riders {
        let lists = [
            &riders.maintainer_removes,
            &riders.setter_removes,
            &riders.gate_green_words,
            &riders.gate_red_words,
            &riders.gate_intent_words,
            &riders.audit_paths,
            &riders.word_paths,
        ];
        let blank = |text: &Option<String>| text.as_ref().is_some_and(|t| t.trim().is_empty());
        if riders.base.trim().is_empty()
            || riders.audit_marker.trim().is_empty()
            || lists.iter().any(|list| empty(list))
            || blank(&riders.stacked_marker)
            || blank(&riders.red_main_title)
            || blank(&riders.gate_workflow)
            || blank(&riders.gate_command)
        {
            return Err(CoorError::Config(format!(
                "the digest rules ({what}) have an empty value in [riders]"
            )));
        }
    }
    if let (Some(min), Some(max)) = (rules.takeover_idle_min_hours, rules.takeover_idle_max_hours) {
        if min > max {
            return Err(CoorError::Config(format!(
                "the digest rules ({what}) have takeover_idle_min_hours ({min}) greater than takeover_idle_max_hours ({max})"
            )));
        }
    }
    if let Some(hours) = rules.other_vendor_wait_hours {
        if !rules.other_vendor_reviews || hours > 87_600 {
            return Err(CoorError::Config(format!(
                "the digest rules ({what}) have other_vendor_wait_hours without other_vendor_reviews = true, or more than 87600 hours"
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
