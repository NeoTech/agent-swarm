//! The layouts that the user selects, the hidden sections and the zoom of the console (NeoTech/agent-swarm#321); Ratatui layout public API and docs/console.md.
use super::{cursor::Focus, layout::Class, model::Model};
use ratatui::layout::Rect;

/// The named layouts, in the order of `L`. Auto is the width rule of #310.
pub(super) const LAYOUTS: [&str; 4] = ["auto", "horizontal", "vertical", "columns"];
const HORIZONTAL: usize = 1;
const VERTICAL: usize = 2;
const COLUMNS: usize = 3;
/// A section side by side with another needs this many columns.
const SECTION_COLUMNS: u16 = 40;
/// A section in a stack needs this many rows. The header and the footer take 2 more.
const SECTION_ROWS: u16 = 6;

/// The parts of the screen that the user can hide. The header and the footer always show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Section {
    Fleet,
    View,
    Detail,
}

impl Section {
    fn name(self) -> &'static str {
        match self {
            Self::Fleet => "Fleet",
            Self::View => "The view",
            Self::Detail => "The detail",
        }
    }
}

/// The choice of the user. The layout and the hidden sections are saved; the zoom is not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Arrange {
    /// An index of LAYOUTS.
    pub layout: usize,
    pub hide_fleet: bool,
    pub hide_view: bool,
    pub hide_detail: bool,
    pub zoom: bool,
}

impl Arrange {
    pub fn hidden(&self, section: Section) -> bool {
        match section {
            Section::Fleet => self.hide_fleet,
            Section::View => self.hide_view,
            Section::Detail => self.hide_detail,
        }
    }
    /// True for a saved choice that the console can show: a known layout, and Fleet or the view.
    pub fn valid(&self) -> bool {
        self.layout < LAYOUTS.len() && !(self.hide_fleet && self.hide_view)
    }
    pub fn name(&self) -> &'static str {
        LAYOUTS.get(self.layout).copied().unwrap_or(LAYOUTS[0])
    }

    /// The draw of `area`, the whole terminal. A chosen layout that does not fit gives the auto
    /// layout and the line that says so.
    pub fn shape(&self, area: Rect) -> (Class, Option<String>) {
        let auto = Class::of(area);
        if auto == Class::TooSmall {
            return (auto, None);
        }
        if self.zoom {
            return (Class::Zoom, None);
        }
        let detail = !self.hide_detail;
        let count = |sections: &[bool]| {
            u16::try_from(sections.iter().filter(|shown| **shown).count()).unwrap_or(u16::MAX)
        };
        let (fleet, view) = (!self.hide_fleet, !self.hide_view);
        let chosen = match self.layout {
            HORIZONTAL => {
                let rows = SECTION_ROWS.saturating_mul(count(&[fleet, view, detail])) + 2;
                (area.height >= rows).then_some(Class::Stacked { detail })
            }
            VERTICAL => (area.width >= SECTION_COLUMNS.saturating_mul(count(&[fleet, view])))
                .then_some(Class::Normal),
            COLUMNS => (area.width
                >= SECTION_COLUMNS.saturating_mul(count(&[fleet, view, detail])))
            .then_some(if detail { Class::Wide } else { Class::Normal }),
            _ => return (Self::auto(auto, detail), None),
        };
        match chosen {
            Some(class) => (class, None),
            None => (
                Self::auto(auto, detail),
                Some(format!(
                    "Layout {} does not fit {}x{}; the auto layout shows. L changes it.",
                    self.name(),
                    area.width,
                    area.height
                )),
            ),
        }
    }

    /// The width rule of #310. A hidden detail gives its column to the others.
    fn auto(class: Class, detail: bool) -> Class {
        if class == Class::Wide && !detail {
            Class::Normal
        } else {
            class
        }
    }
}

impl Model {
    /// `L`: the next named layout.
    pub(super) fn next_layout(&mut self) {
        self.arrange.layout = (self.arrange.layout + 1) % LAYOUTS.len();
        self.say(format!("Layout {}.", self.arrange.name()));
    }
    /// `z`: the focused section has the full window, or the layout comes back.
    pub(super) fn toggle_zoom(&mut self) {
        self.arrange.zoom = !self.arrange.zoom;
        self.say(if self.arrange.zoom {
            "Zoom: the focused pane has the full window. z gives the layout back.".into()
        } else {
            format!("Layout {}.", self.arrange.name())
        });
    }
    /// `F`, `V` or `D`: hide or open a section. Fleet or the view always stays open.
    pub(super) fn toggle_section(&mut self, section: Section) {
        let other = match section {
            Section::Fleet => Some(Section::View),
            Section::View => Some(Section::Fleet),
            Section::Detail => None,
        };
        let hide = !self.arrange.hidden(section);
        if hide && other.is_some_and(|other| self.arrange.hidden(other)) {
            return self.warn(format!(
                "{} stays open: Fleet or the view must show.",
                section.name()
            ));
        }
        match section {
            Section::Fleet => self.arrange.hide_fleet = hide,
            Section::View => self.arrange.hide_view = hide,
            Section::Detail => self.arrange.hide_detail = hide,
        }
        if section == Section::Fleet && hide {
            self.profile = false;
        }
        self.keep_focus_visible();
        let state = if hide { "hidden" } else { "open" };
        // The detail has its own area only in some layouts: say what the key changes.
        let effect = match (section, hide) {
            (Section::Detail, true) => " Enter opens a detail in place of the view.",
            (Section::Detail, false) => {
                " It has its own area in the columns and horizontal layouts, and in auto at 160 columns or more."
            }
            _ => "",
        };
        self.say(format!("{} is {state}.{effect}", section.name()));
    }
    /// The focus is never on a hidden section.
    pub(super) fn keep_focus_visible(&mut self) {
        self.cursor.focus = match self.cursor.focus {
            Focus::Fleet if self.arrange.hide_fleet => Focus::View,
            Focus::View if self.arrange.hide_view => Focus::Fleet,
            focus => focus,
        };
    }
    /// The pane that Tab gives the focus to: the other one, if it shows.
    pub(super) fn other_focus(&self) -> Focus {
        match self.cursor.focus {
            Focus::View if !self.arrange.hide_fleet => Focus::Fleet,
            Focus::Fleet if !self.arrange.hide_view => Focus::View,
            focus => focus,
        }
    }
}
