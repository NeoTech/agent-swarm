//! The Pick order as data: reads schema/pick-order.toml (TOML v1.0); the rules are those of NeoTech/Camcraft AGENTS.md "Issue Law", design from NeoTech/agent-swarm#9.

use serde::Deserialize;

use crate::error::CoorError;

/// The Pick order that the binary holds. `--rules <file>` replaces it.
pub const DEFAULT_RULES: &str = include_str!("../../schema/pick-order.toml");
/// The format version that this build reads.
pub const RULES_VERSION: u32 = 1;
/// The value of `default_priority` that ranks an issue with no priority
/// label after each priority label (#534).
pub const DEFAULT_LAST: &str = "last";
/// The largest lane limit (the same as the broker, docs/protocol.md section 14).
pub const MAX_LANE_LIMIT: u32 = 1000;

/// One key of a lane order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrderKey {
    /// The first priority label of the list first.
    Priority,
    /// An issue without the agent label first.
    UserFiled,
    /// A bug without the agent label first.
    UserBug,
    /// The older issue first.
    Oldest,
}

/// One lane: which issues it holds, its slot limit and its order.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lane {
    pub name: String,
    /// The issue must have each of these labels.
    #[serde(default)]
    pub all_labels: Vec<String>,
    /// The issue must have none of these labels.
    #[serde(default)]
    pub no_labels: Vec<String>,
    /// The most issues of the lane in work. `None` means no limit.
    pub limit: Option<u32>,
    pub order: Vec<OrderKey>,
}

/// The rules of a claim comment.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClaimRules {
    pub prefixes: Vec<String>,
    #[serde(default)]
    pub end_prefixes: Vec<String>,
    /// A comment of a label setter that starts with one of these, then the
    /// name of the claimant, ends the claim of that person.
    #[serde(default)]
    pub release_prefixes: Vec<String>,
    pub live_hours: u32,
    #[serde(default)]
    pub label_setters: Vec<String>,
}

/// The whole Pick order file.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PickRules {
    pub version: u32,
    pub skip_labels: Vec<String>,
    pub priorities: Vec<String>,
    /// The priority of an issue with no priority label (#534): `"last"`
    /// ranks it after each priority label, a label of `priorities` ranks it
    /// as that label. Without the key, such an issue is not given.
    #[serde(default)]
    pub default_priority: Option<String>,
    #[serde(default)]
    pub slot_labels: Vec<String>,
    pub agent_label: String,
    pub bug_label: String,
    pub effort_prefix: String,
    pub lane_order: Vec<String>,
    pub claims: ClaimRules,
    pub lanes: Vec<Lane>,
}

/// True for a lane name that the broker accepts: `a-z`, then `a-z 0-9 -`, at most 32 characters.
pub fn is_lane_name(name: &str) -> bool {
    let mut chars = name.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_lowercase());
    first_ok
        && name.len() <= 32
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn bad(text: impl Into<String>) -> CoorError {
    CoorError::Config(format!("the Pick order file is not valid: {}", text.into()))
}

impl PickRules {
    /// Read and check a Pick order file. The error text has no file content.
    pub fn parse(text: &str) -> Result<PickRules, CoorError> {
        let rules: PickRules =
            toml::from_str(text).map_err(|err| bad(err.message().to_string()))?;
        rules.check()?;
        Ok(rules)
    }

    /// The Pick order of the binary.
    pub fn builtin() -> Result<PickRules, CoorError> {
        PickRules::parse(DEFAULT_RULES)
    }

    fn check(&self) -> Result<(), CoorError> {
        if self.version != RULES_VERSION {
            return Err(bad(format!(
                "version {} is not version {RULES_VERSION}",
                self.version
            )));
        }
        if self.priorities.is_empty() || self.lanes.is_empty() {
            return Err(bad("'priorities' and 'lanes' must not be empty"));
        }
        if let Some(default) = &self.default_priority {
            if default != DEFAULT_LAST && !self.priorities.contains(default) {
                return Err(bad(format!(
                    "'default_priority' must be \"{DEFAULT_LAST}\" or a label of 'priorities'"
                )));
            }
        }
        if self.claims.live_hours == 0 || self.claims.live_hours > 24 * 366 {
            return Err(bad("'claims.live_hours' must be from 1 to 8784"));
        }
        let all_text = [
            &self.skip_labels,
            &self.priorities,
            &self.slot_labels,
            &self.claims.prefixes,
            &self.claims.end_prefixes,
            &self.claims.release_prefixes,
        ];
        if all_text
            .iter()
            .any(|list| list.iter().any(|item| item.trim().is_empty()))
            || self.agent_label.is_empty()
            || self.bug_label.is_empty()
        {
            return Err(bad("a label or a prefix is empty"));
        }
        for (index, lane) in self.lanes.iter().enumerate() {
            if !is_lane_name(&lane.name) {
                return Err(bad("a lane name must be a-z, 0-9 and '-', at most 32 characters, the first one a letter"));
            }
            if self.lanes[..index]
                .iter()
                .any(|other| other.name == lane.name)
            {
                return Err(bad(format!("the lane '{}' is there two times", lane.name)));
            }
            if lane.order.is_empty() {
                return Err(bad(format!("the lane '{}' has no order", lane.name)));
            }
            if lane
                .limit
                .is_some_and(|limit| limit == 0 || limit > MAX_LANE_LIMIT)
            {
                return Err(bad(format!(
                    "the limit of the lane '{}' must be from 1 to {MAX_LANE_LIMIT}",
                    lane.name
                )));
            }
        }
        let mut seen: Vec<&String> = Vec::new();
        for name in &self.lane_order {
            if self.lane(name).is_none() || seen.contains(&name) {
                return Err(bad("'lane_order' must name each lane one time"));
            }
            seen.push(name);
        }
        if seen.len() != self.lanes.len() {
            return Err(bad("'lane_order' must name each lane one time"));
        }
        Ok(())
    }

    /// The lane with this name.
    pub fn lane(&self, name: &str) -> Option<&Lane> {
        self.lanes.iter().find(|lane| lane.name == name)
    }

    /// The first lane whose label rules fit the labels of an issue.
    pub fn lane_of(&self, labels: &[String]) -> Option<&Lane> {
        let has = |label: &String| labels.contains(label);
        self.lanes
            .iter()
            .find(|lane| lane.all_labels.iter().all(has) && !lane.no_labels.iter().any(has))
    }

    /// The position of the best priority label of an issue (0 is picked
    /// first), and the number of priority labels that it has.
    pub fn priority_of(&self, labels: &[String]) -> (Option<usize>, usize) {
        let found: Vec<usize> = self
            .priorities
            .iter()
            .enumerate()
            .filter(|(_, p)| labels.contains(p))
            .map(|(i, _)| i)
            .collect();
        (found.first().copied(), found.len())
    }

    /// The rank of an issue with no priority label, and its priority text:
    /// `None` without `default_priority` (the issue is not given).
    pub fn default_rank(&self) -> Option<(usize, &str)> {
        let default = self.default_priority.as_deref()?;
        if default == DEFAULT_LAST {
            return Some((self.priorities.len(), default));
        }
        let rank = self.priorities.iter().position(|p| p == default)?;
        Some((rank, default))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(list: &[&str]) -> Vec<String> {
        list.iter().map(|l| l.to_string()).collect()
    }

    #[test]
    fn the_builtin_file_is_the_camcraft_pick_order() {
        let rules = PickRules::builtin().unwrap();
        assert_eq!(
            rules.skip_labels,
            labels(&["claimed", "blocked", "in-review", "needs-research", "P?"])
        );
        assert_eq!(rules.priorities.len(), 9);
        assert_eq!(rules.lane_order, labels(&["bug", "enhancement"]));
        let bug = rules.lane("bug").unwrap();
        assert_eq!(
            (bug.limit, &bug.order),
            (
                Some(2),
                &vec![OrderKey::Priority, OrderKey::UserBug, OrderKey::Oldest]
            )
        );
        let enhancement = rules.lane("enhancement").unwrap();
        assert_eq!(
            (enhancement.limit, &enhancement.order),
            (
                Some(2),
                &vec![OrderKey::UserFiled, OrderKey::Priority, OrderKey::Oldest]
            )
        );
        assert_eq!(rules.claims.live_hours, 48);
    }

    #[test]
    fn an_issue_with_enhancement_and_without_bug_is_in_the_enhancement_lane() {
        let rules = PickRules::builtin().unwrap();
        let lane = |list: &[&str]| rules.lane_of(&labels(list)).map(|lane| lane.name.as_str());
        assert_eq!(lane(&["enhancement", "P6"]), Some("enhancement"));
        assert_eq!(lane(&["enhancement", "bug"]), Some("bug"));
        assert_eq!(lane(&["bug"]), Some("bug"));
        assert_eq!(lane(&[]), Some("bug"));
    }

    #[test]
    fn two_priority_labels_are_read_by_the_lower_number() {
        let rules = PickRules::builtin().unwrap();
        assert_eq!(
            rules.priority_of(&labels(&["P7", "P2", "bug"])),
            (Some(1), 2)
        );
        assert_eq!(rules.priority_of(&labels(&["bug"])), (None, 0));
        assert_eq!(rules.priority_of(&labels(&["P?"])), (None, 0));
    }

    #[test]
    fn a_bad_file_is_a_settings_error_with_one_line() {
        let good = DEFAULT_RULES;
        for (from, to) in [
            ("version = 1", "version = 2"),
            ("limit = 2", "limit = 0"),
            ("limit = 2", "limit = 1001"),
            ("name = \"bug\"", "name = \"Bug Lane\""),
            ("name = \"bug\"", "name = \"enhancement\""),
            (
                "lane_order = [\"bug\", \"enhancement\"]",
                "lane_order = [\"bug\"]",
            ),
            (
                "lane_order = [\"bug\", \"enhancement\"]",
                "lane_order = [\"bug\", \"bug\"]",
            ),
            (
                "order = [\"priority\", \"user_bug\", \"oldest\"]",
                "order = [\"newest\"]",
            ),
            (
                "order = [\"priority\", \"user_bug\", \"oldest\"]",
                "order = []",
            ),
            ("live_hours = 48", "live_hours = 0"),
            (
                "agent_label = \"source:agent\"",
                "agent_label = \"source:agent\"\nsurprise = 1",
            ),
            ("priorities = [\"P1\"", "priorities = [\"\", \"P1\""),
        ] {
            assert!(good.contains(from), "{from}");
            let err = PickRules::parse(&good.replacen(from, to, 1)).unwrap_err();
            assert_eq!(err.exit_code(), 2, "{to}");
            assert!(!err.to_string().contains('\n'));
        }
        assert_eq!(PickRules::parse("not toml [").unwrap_err().exit_code(), 2);
        assert_eq!(PickRules::parse("").unwrap_err().exit_code(), 2);
    }

    #[test]
    fn lane_names() {
        assert!(is_lane_name("bug") && is_lane_name("lane-2"));
        for bad in ["", "Bug", "2lane", "a b", "é", &"a".repeat(33)] {
            assert!(!is_lane_name(bad), "{bad}");
        }
    }
}
