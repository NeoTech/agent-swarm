//! The one key table of the console: the handler, the footer and the help read it (NeoTech/agent-swarm#311); Crossterm key codes and docs/console.md.
use super::{
    cursor::Focus,
    model::{Mode, Model},
};
use crossterm::event::KeyCode;

/// Where a key is live. The last variants are modal: no other context is live with them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Context {
    Global,
    /// The focus is on the view pane.
    ViewPane,
    /// The focus is on the Fleet pane.
    FleetPane,
    Fleet,
    /// The focus is on the list of the Messages view.
    Cursor,
    Messages,
    Audit,
    Help,
    /// The text to copy by hand is on the screen.
    CopyText,
    Search,
    Filter,
    To,
    Body,
    Confirm,
    Quit,
    Sending,
    Sent,
}

/// The heading of a key in the help overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Group {
    Global,
    Fleet,
    Messages,
    Audit,
    Send,
}

pub(super) const GROUPS: [(Group, &str); 5] = [
    (Group::Global, "Global"),
    (Group::Fleet, "Fleet"),
    (Group::Messages, "Messages"),
    (Group::Audit, "Audit"),
    (Group::Send, "Send"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Help,
    Quit,
    ForceQuit,
    Close,
    View,
    SelectView,
    Focus,
    Layout,
    Hide,
    Zoom,
    SearchOpen,
    FilterOpen,
    FilterKeep,
    FilterClear,
    Clear,
    Move,
    Page,
    Edge,
    AgentOnly,
    Role,
    Doing,
    Services,
    Retired,
    Gone,
    Kind,
    Unread,
    Thread,
    Outdated,
    Sort,
    Detail,
    Reply,
    Copy,
    Raw,
    Profile,
    Operation,
    Since,
    Reload,
    Message,
    Broadcast,
    Template,
    HelpLine,
    HelpPage,
    SearchKeep,
    SearchClear,
    Erase,
    Field,
    Pick,
    Next,
    Submit,
    Cancel,
    Confirm,
}

pub(super) struct Key {
    pub context: Context,
    pub group: Group,
    /// Empty for Ctrl-C: quit.rs reads the modifier.
    pub codes: &'static [KeyCode],
    pub name: &'static str,
    pub action: Action,
    /// The footer text. Empty: not in the footer.
    pub label: &'static str,
    /// The footer takes the lowest number first.
    pub rank: u8,
    /// The help text. Empty: an entry of another context has the same line.
    pub help: &'static str,
}

use Action as A;
use Context as C;
use Group as G;
use KeyCode::{BackTab, Backspace, Down, End, Enter, Esc, Home, PageDown, PageUp, Tab, Up, F};

const fn ch(c: char) -> KeyCode {
    KeyCode::Char(c)
}

macro_rules! table {
    ($($context:ident $group:ident $codes:expr, $name:literal $action:ident $label:literal $rank:literal $help:literal;)*) => {
        &[$(Key { context: C::$context, group: G::$group, codes: &$codes, name: $name,
            action: A::$action, label: $label, rank: $rank, help: $help }),*]
    };
}

// context, group, codes, shown name, action, footer label, footer rank, help text
#[rustfmt::skip]
pub(super) const KEYS: &[Key] = table![
    Global Global [ch('?')], "?" Help "help" 0 "open or close this help";
    Global Global [ch('q')], "q" Quit "quit" 17 "quit; with a draft, q asks first";
    Global Global [], "Ctrl-C" ForceQuit "" 0 "quit at once and keep the draft";
    Global Global [Esc], "Esc" Close "" 0 "close the help or the detail";
    Global Global [Tab, BackTab], "Tab" Focus "focus" 18 "focus Fleet or the view; Shift-Tab too";
    Global Global [Up, Down, ch('k'), ch('j')], "Up/Down" Move "move" 22 "move in the focused pane; k and j too";
    Global Global [PageUp, PageDown], "PgUp/PgDn" Page "page" 92 "move by one page; scroll a long open detail";
    Global Global [Home, End], "Home/End" Edge "ends" 93 "oldest or newest line; End follows new ones";
    Global Global [ch('1'), ch('2'), ch('3'), ch('4'), ch('5')], "1-5" SelectView "view" 19 "Messages, Leases and queue, Traffic, Connections, Audit";
    Global Global [ch('v')], "v" View "next view" 76 "next view, in the order of 1 to 5";
    Global Global [ch('L')], "L" Layout "layout" 23 "next layout: auto, horizontal, vertical, columns";
    Global Global [ch('F'), ch('V'), ch('D')], "F/V/D" Hide "" 0 "hide or open Fleet, the view pane or the detail";
    Global Global [ch('z')], "z" Zoom "" 0 "zoom the focused pane to the full window; z again ends the zoom";
    ViewPane Global [ch('/')], "/" SearchOpen "search" 16 "with the view focus: search the view; the old text stays";
    Global Global [ch('c')], "c" Clear "clear" 75 "clear the search and all filters";
    FleetPane Fleet [ch('/')], "/" FilterOpen "filter" 16 "with the Fleet focus: filter the fleet as you type";
    FleetPane Fleet [Enter], "Enter" Profile "agent" 20 "with the Fleet focus: show the selected agent";
    Fleet Fleet [ch(' ')], "Space" AgentOnly "only agent" 72 "show only the selected agent";
    Fleet Fleet [ch('r')], "r" Role "role" 65 "next role filter";
    Fleet Fleet [ch('d')], "d" Doing "doing" 70 "next Doing filter";
    Fleet Fleet [ch('s')], "s" Services "services" 80 "show or hide reader and admin services";
    Fleet Fleet [ch('g')], "g" Gone "gone" 85 "show or hide gone agents (no live stream; kept 14 days)";
    Fleet Fleet [ch('R')], "R" Retired "retired" 90 "show or hide retired agents";
    Fleet Fleet [ch('o')], "o" Outdated "outdated" 96 "show only agents with an old client";
    Fleet Fleet [ch('S')], "S" Sort "sort" 97 "next fleet order: broker, name, last seen, Doing";
    Global Global [ch('n')], "n" Unread "unread" 25 "go to the oldest unread person message (bell)";
    Cursor Messages [ch('t')], "t" Thread "thread" 98 "show only the thread of the message; again all";
    Cursor Messages [Enter], "Enter" Detail "detail" 30 "open the detail of the message";
    Cursor Messages [ch('a')], "a" Reply "answer" 71 "write to the sender of the message";
    Cursor Messages [ch('y')], "y" Copy "copy" 91 "copy the URL, or the body; again shows the text";
    Cursor Messages [ch('x')], "x" Raw "JSON" 94 "change the detail between text and raw JSON";
    Messages Messages [ch('f')], "f" Kind "kind" 55 "next message kind filter";
    Audit Audit [ch('f')], "f" Operation "operation" 12 "next operation filter";
    Audit Audit [ch('t')], "t" Since "since" 14 "next time window";
    Audit Audit [ch('u')], "u" Reload "reload" 21 "read the audit lines again";
    Global Send [ch('m')], "m" Message "message" 15 "write to the selected agent, or edit the draft";
    Global Send [ch('b')], "b" Broadcast "broadcast" 60 "write to all";
    Global Send [F(2)], "F2" Template "template" 95 "start a message from a template";
    Help Global [Up, Down], "Up/Down" HelpLine "scroll" 10 "";
    Help Global [PageUp, PageDown], "PgUp/PgDn" HelpPage "page" 20 "";
    Help Global [Esc], "Esc" Close "close" 30 "";
    Help Global [ch('q')], "q" Quit "quit" 40 "";
    Help Global [ch('?')], "?" Help "close help" 0 "";
    CopyText Global [Up, Down], "Up/Down" HelpLine "scroll" 10 "";
    CopyText Global [PageUp, PageDown], "PgUp/PgDn" HelpPage "page" 20 "";
    CopyText Global [Esc], "Esc" Close "close" 30 "";
    CopyText Global [ch('q')], "q" Quit "quit" 40 "";
    Search Global [Enter], "Enter" SearchKeep "keep" 10 "in the search: keep the text and close";
    Search Global [Esc], "Esc" SearchClear "clear" 20 "in the search: clear the text and close";
    Search Global [Backspace], "Backspace" Erase "" 0 "";
    Filter Fleet [Enter], "Enter" FilterKeep "keep" 10 "in the filter: keep it and close";
    Filter Fleet [Esc], "Esc" FilterClear "clear" 20 "in the filter: clear it and close";
    Filter Fleet [Backspace], "Backspace" Erase "" 0 "";
    To Send [Up, Down], "Up/Down" Pick "pick" 10 "in the To field: type to search, then move in the matches";
    To Send [Tab], "Tab" Field "body" 20 "change between the To field and the body";
    To Send [Enter], "Enter" Next "next" 30 "in the To field: go to the body";
    To Send [Esc], "Esc" Cancel "keep draft" 40 "close the send box and keep the draft";
    To Send [F(2)], "F2" Template "template" 50 "";
    To Send [Backspace], "Backspace" Erase "" 0 "";
    Body Send [Enter], "Enter" Submit "send" 10 "in the body: send";
    Body Send [Tab], "Tab" Field "to" 20 "";
    Body Send [Esc], "Esc" Cancel "keep draft" 30 "";
    Body Send [F(2)], "F2" Template "template" 40 "";
    Body Send [Backspace], "Backspace" Erase "" 0 "";
    Confirm Send [ch('y')], "y" Confirm "confirm broadcast" 10 "confirm a broadcast; any other key cancels";
    Sent Send [Enter, Esc], "Enter/Esc" Close "close" 10 "";
    Quit Global [ch('q')], "q" Quit "quit and keep draft" 10 "";
    Quit Global [Esc], "Esc" Cancel "return" 20 "";
];

/// The live contexts, in the order of the lookup.
pub(super) fn contexts(model: &Model) -> &'static [Context] {
    let fleet = model.cursor.focus == Focus::Fleet;
    match model.mode {
        Mode::Browse if model.copy_text.is_some() => &[C::CopyText],
        Mode::Browse if model.help => &[C::Help],
        Mode::Browse if model.panel == super::audit::PANEL && fleet => {
            &[C::Audit, C::FleetPane, C::Global, C::Fleet]
        }
        Mode::Browse if model.panel == super::audit::PANEL => {
            &[C::Audit, C::ViewPane, C::Global, C::Fleet]
        }
        Mode::Browse if model.panel == 0 && fleet => {
            &[C::FleetPane, C::Messages, C::Global, C::Fleet]
        }
        Mode::Browse if model.panel == 0 => {
            &[C::Cursor, C::Messages, C::ViewPane, C::Global, C::Fleet]
        }
        Mode::Browse if fleet => &[C::FleetPane, C::Global, C::Fleet],
        Mode::Browse => &[C::ViewPane, C::Global, C::Fleet],
        Mode::Filter => &[C::Filter],
        Mode::Search => &[C::Search],
        Mode::Target => &[C::To],
        Mode::Compose => &[C::Body],
        Mode::Confirm => &[C::Confirm],
        Mode::Quit => &[C::Quit],
        Mode::Sending => &[C::Sending],
        Mode::Sent(_) => &[C::Sent],
    }
}

/// A send that waits for its retry keeps its target, text and retry key. These actions would change
/// them, so they are off: the handler and the footer both ask here.
pub(super) fn held(model: &Model, action: Action) -> bool {
    model.nonce.is_some()
        && matches!(model.mode, Mode::Browse | Mode::Target | Mode::Compose)
        && matches!(action, A::Broadcast | A::Template | A::Pick | A::Erase)
}

/// What `code` does now; `None` for a key that is typed text or does nothing.
pub(super) fn action(model: &Model, code: KeyCode) -> Option<Action> {
    contexts(model)
        .iter()
        .find_map(|context| {
            KEYS.iter()
                .find(|key| key.context == *context && key.codes.contains(&code))
                .map(|key| key.action)
        })
        .filter(|action| !held(model, *action))
}
