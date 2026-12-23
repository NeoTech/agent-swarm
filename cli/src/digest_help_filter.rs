//! What the caller of `coor digest --help-wanted` asks for and can take (NeoTech/agent-swarm#529, #590): the kinds, the idle hours, the skipped PRs, and the capacity levels of the NeoTech/Camcraft skill `self-assess-compute`.

use crate::digest_help_eval::HelpKind;
use crate::digest_rules::DigestRules;
use crate::error::{one_line, CoorError};

/// Filter options for `coor digest --help-wanted`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WantedFilter {
    pub kinds: Vec<HelpKind>,
    pub idle_min_hours: Option<u32>,
    pub idle_max_hours: Option<u32>,
    /// `--skip` (#590): PRs that the caller refused.
    pub skip: Vec<u64>,
    /// `--capacity` (#590): what the host of the caller can take.
    pub capacity: Capacity,
}

/// The declared capacity of the caller (#590).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Capacity {
    /// No work.
    None,
    /// No local build. An audit runs a test of the review again, and a
    /// takeover runs a gate: only a review can use the PR test runner.
    ReviewOnly,
    /// One local build or more, or no level given: each kind.
    #[default]
    Build,
}

impl Capacity {
    pub fn parse(text: &str) -> Result<Capacity, CoorError> {
        match text.trim().to_ascii_lowercase().as_str() {
            "none" => Ok(Capacity::None),
            "review-only" => Ok(Capacity::ReviewOnly),
            "one-build" | "full" => Ok(Capacity::Build),
            other => Err(CoorError::Usage(format!(
                "unknown --capacity '{}'; expected none, review-only, one-build or full",
                one_line(other)
            ))),
        }
    }

    fn permits(self, kind: HelpKind) -> bool {
        match self {
            Capacity::None => false,
            Capacity::ReviewOnly => kind == HelpKind::Review,
            Capacity::Build => true,
        }
    }
}

impl WantedFilter {
    pub fn includes(&self, kind: HelpKind) -> bool {
        self.capacity.permits(kind) && (self.kinds.is_empty() || self.kinds.contains(&kind))
    }

    /// False when the kinds and the capacity leave nothing to list.
    pub fn any(&self) -> bool {
        [HelpKind::Audit, HelpKind::Review, HelpKind::Takeover]
            .into_iter()
            .any(|kind| self.includes(kind))
    }

    pub fn idle_bounds(&self, rules: &DigestRules) -> Result<(u32, Option<u32>), CoorError> {
        let min = self
            .idle_min_hours
            .unwrap_or_else(|| rules.takeover_idle_min_hours.unwrap_or(1));
        let max = self.idle_max_hours.or(rules.takeover_idle_max_hours);
        if let Some(m) = max {
            if min > m {
                return Err(CoorError::Usage(format!(
                    "--idle-min ({min}) cannot be greater than --idle-max ({m})"
                )));
            }
        }
        Ok((min, max))
    }
}
