//! The width classes, the header line and the tab line of the console (NeoTech/agent-swarm#310); Ratatui layout public API and docs/console.md.
use super::{
    cursor::Focus,
    model::{Mode, Model, ROLES},
    view::{field, safe},
};
use ratatui::{
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
};

/// The smallest terminal that shows the console.
const MIN: (u16, u16) = (60, 16);
/// The first width with two panes, and the first width with three columns.
const NORMAL: u16 = 100;
const WIDE: u16 = 160;
pub(super) const TOO_SMALL: &str = "Terminal too small: need 60x16";

/// The layout of one draw. The draw writes it, so that the keys know what is on the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Class {
    TooSmall,
    /// One pane at a time, with a tab line.
    Narrow,
    /// Fleet and the view pane.
    #[default]
    Normal,
    /// Fleet, the view pane and the detail column.
    Wide,
    /// Issue #321: the sections top to bottom at full width; `detail` adds the detail section.
    Stacked {
        detail: bool,
    },
    /// Issue #321: only the focused pane, with the full window.
    Zoom,
}

impl Class {
    /// True when the detail has its own area, so an opened detail leaves the view pane.
    pub fn detail_area(self) -> bool {
        matches!(self, Self::Wide | Self::Stacked { detail: true })
    }
    /// True when one pane shows at a time, so a view key must give the view the focus.
    pub fn one_pane(self) -> bool {
        matches!(self, Self::Narrow | Self::Zoom)
    }
    pub fn of(area: Rect) -> Self {
        if area.width < MIN.0 || area.height < MIN.1 {
            Self::TooSmall
        } else if area.width < NORMAL {
            Self::Narrow
        } else if area.width < WIDE {
            Self::Normal
        } else {
            Self::Wide
        }
    }
}

const KINDS: [&str; 4] = ["all", "msg", "lease", "event"];

/// The channel, the broker version and each filter that is on. The fleet filter is in the fleet
/// title. A line that does not fit loses the broker commit, then counts the filters that it does
/// not show.
pub(super) fn header(model: &Model, width: u16) -> Line<'static> {
    let broker = if model.health.is_null() {
        &model.data["broker"]
    } else {
        &model.health
    };
    let mut parts = vec![model.channel.clone()];
    // The text that is typed now comes first, so that a narrow terminal does not cut it.
    let searching = model.mode == Mode::Search;
    let search = (searching || !model.search.is_empty()).then(|| {
        let cursor = if searching { "_" } else { "" };
        format!("search: {}{cursor}", model.search)
    });
    if searching {
        parts.extend(search.clone());
    }
    let version = format!("broker {}", field(broker, "version"));
    let at = parts.len();
    parts.push(format!("{version} {}", field(broker, "commit")));
    // Issue #314: unread person messages. It is not a filter, so a cut does not count it.
    // Issue #387: an agent that became stalled counts like an unread person message.
    let unread = model.unread_persons().len() + model.stall_alerts();
    if unread > 0 {
        parts.push(format!("bell {unread}"));
    }
    if crate::install::version::is_newer(broker["version"].as_str().unwrap_or(""), crate::VERSION)
        == Some(true)
    {
        parts.push("run `coor self-update`".into());
    }
    let fixed = parts.len();
    if model.role != 0 {
        parts.push(format!("role {}", ROLES[model.role]));
    }
    if model.doing.filter != 0 {
        parts.push(format!(
            "doing {}",
            super::doing::FILTERS[model.doing.filter]
        ));
    }
    if model.filter_agent {
        let agent = if model.agent_filter.is_empty() {
            model.agent()
        } else {
            &model.agent_filter
        };
        parts.push(format!("agent {agent}"));
    }
    if model.kind != 0 {
        parts.push(format!("kind {}", KINDS[model.kind]));
    }
    if model.outdated {
        parts.push("outdated".into());
    }
    if let Some(thread) = model.thread {
        parts.push(format!("thread {thread}"));
    }
    if !searching {
        parts.extend(search);
    }
    Line::from(fit(parts, at, version, fixed, usize::from(width)))
}

/// One line of at most `width` columns. `parts[at]` has the broker commit and `short` does not.
/// The parts from `fixed` on are filters.
fn fit(mut parts: Vec<String>, at: usize, short: String, fixed: usize, width: usize) -> String {
    let join = |parts: &[String]| safe(&parts.join(" | "));
    let wide = |text: &str| Span::raw(text).width();
    let line = join(&parts);
    if wide(&line) <= width {
        return line;
    }
    parts[at] = short;
    let line = join(&parts);
    if wide(&line) <= width {
        return line;
    }
    let filters = parts.split_off(fixed);
    let hidden = |count: usize| match count {
        0 => String::new(),
        1 => " | +1 filter".to_owned(),
        n => format!(" | +{n} filters"),
    };
    for shown in (0..filters.len()).rev() {
        let line = join(&[&parts[..], &filters[..shown]].concat()) + &hidden(filters.len() - shown);
        if wide(&line) <= width {
            return line;
        }
    }
    // The channel or the typed search alone is too long.
    let tail = hidden(filters.len());
    // A typed search is before the broker. Its end and the cursor must stay.
    if at == 2 {
        parts.truncate(at);
        parts.push("…".into());
    }
    let head = join(&parts);
    let mut keep = head.chars().count().min(width);
    loop {
        let line = super::help::elide(&head, keep) + &tail;
        if wide(&line) <= width || keep <= 1 {
            return line;
        }
        keep -= 1;
    }
}

/// The tab line of a narrow terminal. Brackets and bold mark the pane on the screen.
pub(super) fn tabs(model: &Model) -> Line<'static> {
    const NAMES: [&str; 6] = [
        "Fleet",
        "1 Messages",
        "2 Leases",
        "3 Traffic",
        "4 Conn",
        "5 Audit",
    ];
    let current = match model.cursor.focus {
        Focus::Fleet => 0,
        Focus::View => model.panel + 1,
    };
    let mut spans = Vec::new();
    // Issue #321: a hidden Fleet has no tab, as Tab does not go there.
    let first = usize::from(model.arrange.hide_fleet);
    for (index, name) in NAMES.into_iter().enumerate().skip(first) {
        if index > first {
            spans.push(Span::raw("  "));
        }
        spans.push(if index == current {
            Span::styled(
                format!("[{name}]"),
                Style::default().add_modifier(Modifier::BOLD),
            )
        } else {
            Span::raw(name)
        });
    }
    Line::from(spans)
}
