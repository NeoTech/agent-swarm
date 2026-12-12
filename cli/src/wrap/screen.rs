//! The state of the input field of a wrapped tool, read from a screen model (NeoTech/agent-swarm#446, #453, #476); the claude profile is from screens of Claude Code 2.1.346, recorded on 2026-12-12.

/// How the input field of one tool looks on the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    /// The name of the tool.
    pub name: String,
    /// The text at the start of the input line, at the left edge.
    pub prompt: String,
    /// True when a line of `─` is above the input line and a line of `─`
    /// closes the field below it (a long input wraps onto more rows).
    pub framed: bool,
    /// Texts of a dialog. While one shows, nothing is typed.
    pub dialog: Vec<String>,
    /// True when the tool takes typed input while it works on a turn and
    /// keeps it for the model (Claude Code: `Queued`, #464). False: a direct
    /// line waits for a quiet tool.
    pub input_when_busy: bool,
    /// The start of the mark that the tool shows in the field in place of a
    /// long typed text, as of a paste (Claude Code: `[Pasted text #1 +3
    /// lines]`, #476). `None`: the tool shows the text itself.
    pub paste_mark: Option<String>,
}

impl Profile {
    /// The built-in profile of a tool. `None`: the tool has no profile, so
    /// `coor wrap` types nothing.
    pub fn built_in(tool: &str) -> Option<Profile> {
        (tool == "claude").then(|| Profile {
            name: "claude".into(),
            prompt: "❯".into(),
            framed: true,
            dialog: CLAUDE_DIALOG
                .iter()
                .map(|text| (*text).to_string())
                .collect(),
            input_when_busy: true,
            paste_mark: Some(CLAUDE_PASTE_MARK.into()),
        })
    }
}

/// Texts that a dialog of Claude Code shows: the permission question, its
/// footer and the footer of a selection such as the folder trust question
/// (#449). A text that shows in the transcript only holds the lines; it never
/// lets coor type.
const CLAUDE_DIALOG: [&str; 4] = [
    "Do you want to",
    "Esc to cancel",
    "Enter to confirm",
    "enter to confirm",
];

/// The start of the field text of Claude Code 2.1.346 for a long typed line,
/// seen with a direct line of 1241 characters (#476).
const CLAUDE_PASTE_MARK: &str = "[Pasted text #";

/// True when the row is the selected option of a numbered menu: the prompt
/// glyph, then `1.` or a different number with a dot (#449). Spaces before
/// the glyph and between the glyph and the number are allowed.
fn menu_cursor(line: &str, prompt: &str) -> bool {
    let Some(rest) = line.trim_start().strip_prefix(prompt) else {
        return false;
    };
    let rest = rest.trim_start_matches(|c: char| c.is_whitespace());
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    digits > 0 && rest[digits..].starts_with('.')
}

/// The input field as the screen shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    /// The field shows and has no text (a dim hint text is not text).
    Empty,
    /// The field shows and has text, on one row or on more rows (a long
    /// line that wraps, or an input of several lines).
    Text,
    /// No input field shows: a dialog, a menu or a different screen.
    Absent,
}

impl Field {
    /// The name of the state for the log.
    pub fn name(self) -> &'static str {
        match self {
            Field::Empty => "empty",
            Field::Text => "text",
            Field::Absent => "absent",
        }
    }
}

/// The number of lower rows in the trace of the screen.
const SHAPE_ROWS: u16 = 12;

/// The form of the lower rows of the screen for the trace (#476), with no
/// text of a row: for each row `.` (blank), `frame`, or the counts of text
/// cells (`t`) and dim cells (`d`), with `prompt` before a row that starts
/// with the prompt of the profile.
pub fn shape(screen: &vt100::Screen, profile: &Profile) -> String {
    let (rows, cols) = screen.size();
    let (cursor_row, cursor_col) = screen.cursor_position();
    let first = rows.saturating_sub(SHAPE_ROWS);
    let lines: Vec<String> = screen.rows(0, cols).collect();
    let mut parts = Vec::new();
    for row in first..rows {
        let line = lines.get(usize::from(row)).map_or("", String::as_str);
        let frame = line.chars().take_while(|c| *c == '─').count() >= FRAME_MIN;
        let cells = (0..cols).filter_map(|col| screen.cell(row, col));
        let visible: Vec<&vt100::Cell> = cells
            .filter(|cell| cell.contents().chars().any(|c| !c.is_whitespace()))
            .collect();
        let text = visible.iter().filter(|cell| !cell.dim()).count();
        let dim = visible.len() - text;
        let form = if frame {
            "frame".to_string()
        } else if visible.is_empty() {
            ".".to_string()
        } else if !profile.prompt.is_empty() && line.starts_with(profile.prompt.as_str()) {
            format!("prompt t{text}/d{dim}")
        } else {
            format!("t{text}/d{dim}")
        };
        parts.push(format!("{row}:{form}"));
    }
    format!(
        "screen {cols}x{rows}, cursor {cursor_row},{cursor_col}, alternate {}, rows {}",
        screen.alternate_screen(),
        parts.join(" | ")
    )
}

/// The least number of `─` characters of a frame line.
const FRAME_MIN: usize = 10;

/// True for a cell with visible text. A dim hint text is not text.
pub fn is_text(cell: &vt100::Cell) -> bool {
    !cell.dim() && cell.contents().chars().any(|c| !c.is_whitespace())
}

/// The rows of the input field, as (first, end). `None`: no field shows.
fn rows(screen: &vt100::Screen, profile: &Profile) -> Option<(usize, usize)> {
    let (rows, cols) = screen.size();
    let lines: Vec<String> = screen.rows(0, cols).collect();
    let frame = |row: usize| {
        lines
            .get(row)
            .is_some_and(|line| line.chars().take_while(|c| *c == '─').count() >= FRAME_MIN)
    };
    // A framed field is the prompt row and each row down to the closing
    // frame line: a long line wraps onto more rows inside the frame.
    let closing = |row: usize| ((row + 1)..lines.len()).find(|&below| frame(below));
    (0..usize::from(rows)).rev().find_map(|row| {
        if !lines[row].starts_with(profile.prompt.as_str()) {
            return None;
        }
        if !profile.framed {
            return Some((row, row + 1));
        }
        if row == 0 || !frame(row - 1) {
            return None;
        }
        closing(row).map(|end| (row, end))
    })
}

/// The rows of the input field when it has the focus, as (first, end).
/// `None`: no field shows, a dialog shows outside the field, or a menu has
/// the focus (#449).
fn focused(screen: &vt100::Screen, profile: &Profile) -> Option<(usize, usize)> {
    let (first, end) = rows(screen, profile)?;
    let lines: Vec<String> = screen.rows(0, screen.size().1).collect();
    // The text in the field is not a dialog: a typed line that contains a
    // dialog text must get its Enter, else it holds each later line (#449).
    let dialog = |line: &str| {
        let mut texts = profile.dialog.iter().filter(|text| !text.is_empty());
        texts.any(|text| line.contains(text.as_str()))
    };
    if lines
        .iter()
        .enumerate()
        .any(|(row, line)| !(first..end).contains(&row) && dialog(line))
    {
        return None;
    }
    // A menu with a selected option shows on a different row: the menu, not
    // the field, has the focus, also when an empty framed row shows (#449).
    if lines
        .iter()
        .enumerate()
        .any(|(row, line)| row != first && menu_cursor(line, profile.prompt.as_str()))
    {
        return None;
    }
    Some((first, end))
}

/// The cells with visible text in the field, in order: the rows of the
/// field, without the prompt.
fn text_cells<'a>(
    screen: &'a vt100::Screen,
    profile: &Profile,
    (first, end): (usize, usize),
) -> impl Iterator<Item = &'a vt100::Cell> {
    let cols = screen.size().1;
    let skip = u16::try_from(profile.prompt.chars().count()).unwrap_or(u16::MAX);
    (first..end).flat_map(move |row| {
        let from = if row == first { skip } else { 0 };
        let row = u16::try_from(row).unwrap_or(u16::MAX);
        (from..cols).filter_map(move |col| screen.cell(row, col).filter(|c| is_text(c)))
    })
}

/// The text in the input field, without the prompt and without white space
/// (a long line wraps, and a tool can indent the next rows). Empty when no
/// field shows. A dim hint text is not text (#453).
pub fn field_text(screen: &vt100::Screen, profile: &Profile) -> String {
    focused(screen, profile)
        .map(|found| {
            text_cells(screen, profile, found)
                .flat_map(|cell| cell.contents().chars().collect::<Vec<_>>())
                .filter(|c| !c.is_whitespace())
                .collect()
        })
        .unwrap_or_default()
}

/// The typed line as `field_text` reads it when the field shows it.
pub fn compact(line: &str) -> String {
    line.chars().filter(|c| !c.is_whitespace()).collect()
}

/// How the field text compares with the typed line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Typed {
    /// The field shows the typed line: the whole line, or the paste mark of
    /// the tool in place of it.
    Line,
    /// The field shows a start of the typed line, or nothing: not yet a
    /// proof, and not other text.
    Start,
    /// The field shows other text, for example of the user or of the tool.
    Other,
}

/// Compare the field text with the typed line, both as `compact` gives
/// them. The one compare for the Enter and for a late Enter (#453, #476).
/// A field text that starts with the paste mark of the profile is the
/// typed line: a typed line starts with `[coor`, never with the mark, and a
/// paste of the user is a key, so it stops the Enter before this compare.
pub fn compare(shown: &str, line: &str, paste_mark: Option<&str>) -> Typed {
    let mark = paste_mark.map(compact).filter(|mark| !mark.is_empty());
    let pasted = mark.is_some_and(|mark| shown.starts_with(&mark) && !line.starts_with(&mark));
    if shown == line || pasted {
        Typed::Line
    } else if line.starts_with(shown) {
        Typed::Start
    } else {
        Typed::Other
    }
}

/// Read the input field from the screen.
pub fn field(screen: &vt100::Screen, profile: &Profile) -> Field {
    let Some((first, end)) = focused(screen, profile) else {
        return Field::Absent;
    };
    let typed = text_cells(screen, profile, (first, end)).next().is_some();
    if typed {
        Field::Text
    } else if end - first == 1 {
        Field::Empty
    } else {
        // Empty rows below the prompt: not the field of one line that the
        // profile knows.
        Field::Absent
    }
}

#[cfg(test)]
#[path = "screen_tests.rs"]
mod tests;
