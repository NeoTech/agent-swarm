//! Console formatting and saved filters from docs/console.md, Jiff and Serde public APIs.
use super::model::{Model, ROLES};
use crate::error::CoorError;
use jiff::{tz::TimeZone, Timestamp};
use ratatui::style::Color;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

pub(super) const TEMPLATES: [&str; 4] = [
    "FYI: maintenance on <host> at <time>; jobs there may stop.",
    "Heads-up: main is red (#<N>); merges wait for the fix.",
    "Please release issue:<N> if your job has ended.",
    "Hello from <name>: watching the board.",
];
pub(super) fn has_placeholders(body: &str) -> bool {
    body.split('<').skip(1).any(|part| part.contains('>'))
}
pub(super) fn local_time(text: &str) -> String {
    text.parse::<Timestamp>()
        .map(|date| {
            date.to_zoned(TimeZone::system())
                .strftime("%Y-%m-%d %H:%M:%S %:z")
                .to_string()
        })
        .unwrap_or_else(|_| "unknown".into())
}
pub(super) fn short_time(text: &str) -> String {
    text.parse::<Timestamp>()
        .map(|date| {
            date.to_zoned(TimeZone::system())
                .strftime("%H:%M:%S")
                .to_string()
        })
        .unwrap_or_else(|_| "unknown".into())
}
pub(super) fn seen(text: &str, now: i64) -> String {
    let age = text
        .parse::<Timestamp>()
        .ok()
        .map(|date| {
            format!(
                "{} min ago",
                now.saturating_sub(date.as_millisecond()).max(0) / 60_000
            )
        })
        .unwrap_or_else(|| "unknown".into());
    format!("{} ({age})", local_time(text))
}
pub(super) fn lease_color(lease: &Value, now: i64) -> Color {
    let thresholds: Value =
        serde_json::from_str(include_str!("../../../worker/src/lease_age.json"))
            .unwrap_or(Value::Null);
    let kind = lease["kind"].as_str().unwrap_or("short");
    let limits = thresholds.get(kind).unwrap_or(&thresholds["short"]);
    let amber = limits[0].as_f64().unwrap_or(1.5) * 3_600_000.0;
    let red = limits[1].as_f64().unwrap_or(3.0) * 3_600_000.0;
    let age = now.saturating_sub(lease["taken_ms"].as_i64().unwrap_or(now)) as f64;
    if age >= red {
        Color::Red
    } else if age >= amber {
        Color::Yellow
    } else {
        Color::Reset
    }
}
pub(super) fn lease_text(lease: &Value, now: i64) -> String {
    let age = now
        .saturating_sub(lease["taken_ms"].as_i64().unwrap_or(now))
        .max(0)
        / 60_000;
    format!("{} | {age} min", lease["key"].as_str().unwrap_or("unknown"))
}
/// One queue line: kind, PR and state, the PRs that a merge entry waits for
/// (#186) and its review state (#185). The broker computes both on each read.
pub(super) fn queue_text(queue: &Value) -> String {
    let waits: Vec<String> = queue["waits_for"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|pr| format!("#{pr}"))
        .collect();
    let waits = if waits.is_empty() {
        String::new()
    } else {
        format!(" waits for {}", waits.join(","))
    };
    let review = match (queue["review_warning"].as_str(), queue["kind"].as_str()) {
        (Some(warning), _) => format!(" no clean review ({warning})"),
        (None, Some("merge")) if queue["review"]["verdict"] == "clean" => " clean review".into(),
        _ => String::new(),
    };
    format!(
        "Queue {} PR {} {}{waits}{review}",
        super::view::field(queue, "kind"),
        queue["pr"],
        super::view::field(queue, "state")
    )
}
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Filters {
    search: String,
    fleet: String,
    agent: String,
    role: usize,
    services: bool,
    kind: usize,
    doing: usize,
    outdated: bool,
    sort: usize,
    // Issue #321: the layout and the hidden sections; the zoom is not kept.
    layout: usize,
    hide_fleet: bool,
    hide_view: bool,
    hide_detail: bool,
    // Issue #387: `stalled_bell = false` turns the stalled alert off; the default is on.
    stalled_bell: Option<bool>,
    seen: super::bell::Marks,
}
impl Model {
    /// The colour of a lease line (#357). The holder of a lease that works in a session (a status `session`
    /// that is not stale and not stalled, #387) has no age warning: the holder renews the lease and the work is in progress.
    pub fn lease_tone(&self, lease: &Value, now: i64) -> Color {
        let holder = lease["holder"].as_str().unwrap_or("");
        let working = self.data["agents"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|agent| agent["agent_id"] == holder)
            .is_some_and(|agent| {
                agent["status"]["state"] == "session"
                    && agent["status"]["stale"] != true
                    && agent["status"]["stalled"] != true
            });
        if working {
            Color::Reset
        } else {
            lease_color(lease, now)
        }
    }
    pub fn targets(&self) -> Vec<(String, String)> {
        let mut targets = vec![("all".into(), "all".into())];
        // Issues #162 and #238: a retired or gone agent is not a target until R or g shows it.
        let agents = self.data["agents"].as_array().into_iter().flatten();
        for agent in agents.filter(|a| self.listed(a)) {
            if let Some(id) = agent["agent_id"].as_str() {
                targets.push((id.into(), self.display(id)));
            }
        }
        targets
    }
    pub fn restore_filters(&mut self, home: &Path) -> Result<(), CoorError> {
        let text = match std::fs::read_to_string(home.join("console.toml")) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(_) => return Err(CoorError::Io("cannot read console filters".into())),
        };
        let filters: Filters = toml::from_str(&text)
            .map_err(|_| CoorError::Config("invalid console filters".into()))?;
        let arrange = super::arrange::Arrange {
            layout: filters.layout,
            hide_fleet: filters.hide_fleet,
            hide_view: filters.hide_view,
            hide_detail: filters.hide_detail,
            zoom: false,
        };
        if filters.search.len() > super::find::MAX_BYTES
            || filters.fleet.len() > super::find::MAX_BYTES
            || filters.role >= ROLES.len()
            || filters.kind > 3
            || filters.doing >= super::doing::FILTERS.len()
            || filters.sort >= super::fleet_order::SORTS.len()
            || !arrange.valid()
            || (!filters.agent.is_empty() && !crate::message::is_agent_id(&filters.agent))
        {
            return Err(CoorError::Config("invalid console filters".into()));
        }
        self.search = filters.search;
        self.fleet_filter = filters.fleet;
        self.role = filters.role;
        self.kind = filters.kind;
        self.doing.filter = filters.doing;
        self.outdated = filters.outdated;
        self.sort = filters.sort;
        self.arrange = arrange;
        self.keep_focus_visible();
        self.restore_marks(&filters.seen);
        self.set_stalled_bell(filters.stalled_bell.unwrap_or(true));
        self.show_services = filters.services;
        // Resolve against the unfiltered snapshot, then use an independent ID for the filter.
        self.agent_filter = filters.agent;
        self.filter_agent = !self.agent_filter.is_empty();
        Ok(())
    }
    pub fn save_filters(&self, home: &Path) -> Result<(), CoorError> {
        // A search text with a token form is not kept on disk: the file is not private (#154).
        let safe = |text: &str| {
            if crate::message::contains_token(text) {
                String::new()
            } else {
                text.to_owned()
            }
        };
        let (search, fleet) = (safe(&self.search), safe(&self.fleet_filter));
        let filters = serde_json::json!({"search":search,"fleet":fleet,"agent":if self.filter_agent { self.agent_filter.as_str() } else { "" },"role":self.role,"services":self.show_services,"kind":self.kind,"doing":self.doing.filter});
        let text = format!(
            "search = {}\nfleet = {}\nagent = {}\nrole = {}\nservices = {}\nkind = {}\ndoing = {}\noutdated = {}\nsort = {}\nlayout = {}\nhide_fleet = {}\nhide_view = {}\nhide_detail = {}\nstalled_bell = {}\n{}",
            filters["search"],
            filters["fleet"],
            filters["agent"],
            filters["role"],
            filters["services"],
            filters["kind"],
            filters["doing"],
            self.outdated,
            self.sort,
            self.arrange.layout,
            self.arrange.hide_fleet,
            self.arrange.hide_view,
            self.arrange.hide_detail,
            self.stalled_bell(),
            self.marks_toml(home)
        );
        std::fs::write(home.join("console.toml"), text)
            .map_err(|_| CoorError::Io("cannot save console filters".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::queue_text;
    use serde_json::json;

    #[test]
    fn a_queue_line_shows_the_dependencies_and_the_review_state() {
        let merge = json!({"kind": "merge", "pr": 7, "state": "waiting", "waits_for": [5],
            "review_warning": "no_review"});
        assert_eq!(
            queue_text(&merge),
            "Queue merge PR 7 waiting waits for #5 no clean review (no_review)"
        );
        let clean = json!({"kind": "merge", "pr": 8, "state": "active",
            "review": {"verdict": "clean", "agent": "reviewer", "at": 1}});
        assert_eq!(queue_text(&clean), "Queue merge PR 8 active clean review");
        let old = json!({"kind": "merge", "pr": 9, "state": "waiting"});
        assert_eq!(
            queue_text(&old),
            "Queue merge PR 9 waiting",
            "an older broker sends no review fields"
        );
        let review = json!({"kind": "review", "pr": 9, "state": "reserved"});
        assert_eq!(queue_text(&review), "Queue review PR 9 reserved");
    }
}
