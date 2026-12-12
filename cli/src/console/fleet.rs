//! The Fleet pane: the compact entries and the full lines of one agent (NeoTech/agent-swarm#310); Ratatui List widget public API and docs/console.md.
use super::{
    colour,
    cursor::Focus,
    extras, find, host_view,
    keys::{self, Context},
    layout::Class,
    live,
    model::{Mode, Model},
    pane, preflight_view, status, version_view,
    view::{field, safe},
};
use crossterm::event::KeyCode;
use ratatui::{
    layout::Rect,
    text::{Line, Span},
    widgets::{ListItem, ListState},
    Frame,
};
use serde_json::Value;

/// On a narrow terminal the detail under the selected entry leaves room for this many agents.
const MIN_AGENTS: usize = 8;
const INDENT: &str = "  ";
/// The most lines that the filter adds to an entry. The list cannot draw an entry that is taller
/// than the pane.
const MATCH_LINES: usize = 3;

pub(super) fn held<'a>(model: &'a Model, id: &str) -> Vec<&'a Value> {
    let now = model.data["broker_time"].as_i64().unwrap_or(0);
    model.data["leases"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|lease| {
            lease["holder"] == id
                && lease["expires_ms"]
                    .as_i64()
                    .is_some_and(|expiry| expiry > now)
        })
        .collect()
}

/// Issue #238: the alias and the agent id, then the role.
fn name_line(model: &Model, agent: &Value, words: &[String]) -> Line<'static> {
    let id = agent["agent_id"].as_str().unwrap_or("");
    let name = model.display(id);
    let name = if name == id {
        name
    } else {
        format!("{name} [{id}]")
    };
    let text = safe(&format!("{name} ({})", field(agent, "role")));
    find::highlight(Line::from(text), words, 0)
}

/// The live state; the fleet filter marks it.
fn state_spans(state: &'static str, words: &[String]) -> Vec<Span<'static>> {
    let state = Line::from(Span::styled(state, colour::state_style(state)));
    find::highlight(state, words, 0).spans
}

fn shared(agent: &Value) -> Option<String> {
    agent["streams"]
        .as_u64()
        .filter(|n| *n > 1)
        .map(|n| format!("{n} sessions use this name"))
}

/// Issue #463: `client: wrap (claude, nudges on)`; none for an agent with no live stream.
pub(super) fn client_line(agent: &Value) -> Option<Line<'static>> {
    crate::client_kind::agent_label(agent).map(|text| Line::from(safe(&format!("client: {text}"))))
}

fn unread(agent: &Value) -> String {
    let more = if agent["unread_more"] == true {
        "+"
    } else {
        ""
    };
    format!("{}{more} unread", agent["unread"])
}

/// One lease line of an agent. Issue #293: a PR lease shows as pr:N and follows the issue lease
/// it references.
pub(super) fn lease_row(model: &Model, lease: &Value, grouped: bool, now: i64) -> Line<'static> {
    let mark = if grouped { "↳ " } else { "" };
    model.lease_line(
        format!("{mark}{}", model.lease_text(lease, now)),
        lease,
        model.lease_tone(lease, now),
    )
}

/// The fleet lines of one agent with its leases.
fn full(model: &Model, agent: &Value, words: &[String]) -> Vec<Line<'static>> {
    let id = agent["agent_id"].as_str().unwrap_or("");
    let now = model.data["broker_time"].as_i64().unwrap_or(0);
    let mut lines = summary(model, agent, words);
    for (lease, grouped) in model.grouped(&held(model, id)) {
        let line = lease_row(model, lease, grouped, now);
        lines.push(find::highlight(line, words, 0));
    }
    lines
}

/// What the console knows of one agent, without its leases. The first line is the name.
pub(super) fn summary(model: &Model, agent: &Value, words: &[String]) -> Vec<Line<'static>> {
    let id = agent["agent_id"].as_str().unwrap_or("");
    let now = model.data["broker_time"].as_i64().unwrap_or(0);
    let marked = |line: Line<'static>| find::highlight(line, words, 0);
    let state = live::state(agent);
    let bar = if state.is_some() { " | " } else { "" };
    let mut counts = state_spans(state.unwrap_or_default(), words);
    let shared = shared(agent).map(|text| format!(" | {text}"));
    counts.push(Span::raw(format!(
        "{bar}{} streams | {}{}",
        agent["streams"],
        unread(agent),
        shared.unwrap_or_default()
    )));
    let mut lines = vec![name_line(model, agent, words)];
    // Issue #275: an outdated client gets the update mark of the web Fleet.
    lines.extend(version_view::line(agent, &model.data["broker"]));
    // Issue #463: the client kind of each live stream, as in the web Fleet.
    lines.extend(client_line(agent).map(marked));
    // The first span of the owner line is the word `owner`.
    if let Some(line) = model.owner_line(agent, words) {
        lines.push(find::highlight(line, words, 1));
    }
    lines.push(Line::from(extras::seen(
        agent["last_seen"].as_str().unwrap_or(""),
        now,
    )));
    // Issue #265: the last preflight result is under Last seen, as in the web Fleet.
    lines.extend(preflight_view::line(agent, now).map(marked));
    // Issue #370: the newest host snapshot, with the stale mark in text.
    lines.extend(host_view::line(&model.data, id).map(marked));
    lines.push(Line::from(counts));
    // The first span is the word `Doing:`.
    let doing = model.doing_line(id);
    lines.push(find::highlight(doing, words, 1));
    lines.extend(status::lines(agent, now).into_iter().map(marked));
    lines
}

/// The compact entry: the name and the live state, then what the agent does and each warning.
/// `one_line` is the narrow form.
fn compact(model: &Model, agent: &Value, words: &[String], one_line: bool) -> Vec<Line<'static>> {
    let id = agent["agent_id"].as_str().unwrap_or("");
    let now = model.data["broker_time"].as_i64().unwrap_or(0);
    let mut head = name_line(model, agent, words).spans;
    if let Some(state) = live::state(agent) {
        head.push(Span::raw(" | "));
        head.extend(state_spans(state, words));
    }
    let mut parts: Vec<Vec<Span<'static>>> = Vec::new();
    if agent["unread"].as_u64().is_some_and(|n| n > 0) {
        parts.push(vec![Span::raw(unread(agent))]);
    }
    parts.extend(shared(agent).map(|text| vec![Span::raw(text)]));
    if let Some(line) = version_view::line(agent, &model.data["broker"]) {
        parts.push(vec![Span::styled("update", line.style)]);
    }
    // Issue #463: the client kinds, as the web Fleet shows them under the role.
    parts.extend(crate::client_kind::agent_label(agent).map(|text| vec![Span::raw(safe(&text))]));
    let doing = model.doing_line(id);
    parts.push(find::highlight(doing, words, 1).spans);
    // Issue #370: a host flag (`stale`, `overloaded`) shows without the detail.
    parts.extend(host_view::warning(&model.data, id).map(|text| vec![Span::raw(text)]));
    let waiting =
        preflight_view::line(agent, now).filter(|_| agent["preflight"]["result"] == "wait");
    let status = status::lines(agent, now).into_iter().next();
    for line in [waiting, status].into_iter().flatten() {
        let style = line.style;
        let spans = find::highlight(line, words, 0).spans;
        parts.push(
            spans
                .into_iter()
                .map(|span| {
                    let own = span.style;
                    span.style(style.patch(own))
                })
                .collect(),
        );
    }
    let mut tail = Vec::new();
    for part in parts {
        if !tail.is_empty() {
            tail.push(Span::raw(" | "));
        }
        tail.extend(part);
    }
    if one_line {
        head.push(Span::raw(" | "));
        head.extend(tail);
        vec![Line::from(head)]
    } else {
        tail.insert(0, Span::raw(INDENT));
        vec![Line::from(head), Line::from(tail)]
    }
}

fn indented(mut line: Line<'static>) -> Line<'static> {
    line.spans.insert(0, Span::raw(INDENT));
    line
}

/// One entry of the list. `room` is the number of detail rows of a selected narrow entry.
fn entry(
    model: &Model,
    agent: &Value,
    words: &[String],
    one_line: bool,
    room: usize,
) -> Vec<Line<'static>> {
    let mut lines = compact(model, agent, words, one_line);
    if words.is_empty() && room == 0 {
        return lines;
    }
    let full = full(model, agent, words);
    let shown = lines.iter().map(Line::to_string).collect::<String>();
    let shown = shown.to_lowercase();
    // Issue #301: a match must be on the screen, so a line with a hidden match comes along.
    let hidden: Vec<&String> = words
        .iter()
        .filter(|word| !shown.contains(word.as_str()))
        .collect();
    let (mut matched, mut rest): (Vec<_>, Vec<_>) = full.into_iter().skip(1).partition(|line| {
        let text = line.to_string().to_lowercase();
        hidden.iter().any(|word| text.contains(word.as_str()))
    });
    if matched.len() > MATCH_LINES {
        rest.splice(0..0, matched.split_off(MATCH_LINES));
    }
    lines.extend(matched.into_iter().map(indented));
    if room == 0 {
        return lines;
    }
    let more = rest.len().saturating_sub(room);
    let take = if more == 0 { rest.len() } else { room - 1 };
    let left = rest.len() - take;
    lines.extend(rest.into_iter().take(take).map(indented));
    if left > 0 {
        let hint = more_hint(model);
        lines.push(indented(Line::from(format!("+{left} more{hint}"))));
    }
    lines
}

/// The keys that lead to the whole detail, from the key table. In the filter, Enter first keeps
/// the filter.
fn more_hint(model: &Model) -> String {
    let steps: &[Context] = match model.mode {
        Mode::Filter => &[Context::Filter, Context::FleetPane],
        Mode::Browse if !model.help => &[Context::FleetPane],
        _ => &[],
    };
    let named: Vec<String> = steps
        .iter()
        .filter_map(|context| {
            keys::KEYS
                .iter()
                .find(|key| key.context == *context && key.codes.contains(&KeyCode::Enter))
        })
        .map(|key| format!("{} {}", key.name, key.label))
        .collect();
    if named.is_empty() {
        String::new()
    } else {
        format!(": {}", named.join(", "))
    }
}

fn title(model: &Model, count: usize) -> String {
    // Issue #238: gone agents are folded into a count; g shows them.
    let gone = match (model.show_gone, model.gone_count()) {
        (true, _) => " | g hides gone".to_owned(),
        (false, 0) => String::new(),
        (false, n) => format!(" | {n} gone, 14 days: g"),
    };
    // Issue #301: the count and the filter text are first, so a narrow column keeps them.
    let shown = if model.mode == Mode::Filter || !model.fleet_filter.is_empty() {
        let cursor = if model.mode == Mode::Filter { "_" } else { "" };
        format!(
            "{count} of {}) /{}{cursor}",
            model.unfiltered_agents().len(),
            safe(&model.fleet_filter)
        )
    } else {
        format!("{count})")
    };
    let order = match model.sort {
        0 => String::new(),
        sort => format!(" by {}", super::fleet_order::SORTS[sort]),
    };
    format!("Fleet ({shown}{order}{gone} | s services | R retired")
}

pub(super) fn draw(frame: &mut Frame, model: &Model, area: Rect) {
    let words = find::words(&model.fleet_filter);
    let agents = model.agents();
    let count = agents.len();
    // Issue #264: the Churning box is above the fleet when a lease churns.
    let area = super::churn::draw_box(frame, model, area);
    let rows = usize::from(area.height.saturating_sub(2));
    let narrow = model.size.get() == Class::Narrow;
    let entries: Vec<Vec<Line>> = agents
        .iter()
        .enumerate()
        .map(|(index, agent)| {
            let room = if narrow && index == model.selected {
                rows.saturating_sub(MIN_AGENTS)
            } else {
                0
            };
            entry(model, agent, &words, narrow, room)
        })
        .collect();
    let heights: Vec<usize> = entries.iter().map(Vec::len).collect();
    let mut selection = ListState::default().with_selected((count > 0).then_some(model.selected));
    let block = pane::block(model, Focus::Fleet, title(model, count));
    let items = entries.into_iter().map(ListItem::new).collect();
    frame.render_stateful_widget(pane::list(items, block), area, &mut selection);
    model
        .cursor
        .fleet_page
        .set(pane::page(&heights, selection.offset(), rows));
}
