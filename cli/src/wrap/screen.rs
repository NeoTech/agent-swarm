//! The state of the input field of a wrapped tool, read from a screen model (NeoTech/agent-swarm#446); the claude profile is from screens of Claude Code 2.1.346, recorded on 2026-12-12.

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

/// The rows of the input field: the prompt row and the end (exclusive).
fn locate(lines: &[String], profile: &Profile) -> Option<(usize, usize)> {
    let frame = |row: usize| {
        lines
            .get(row)
            .is_some_and(|line| line.chars().take_while(|c| *c == '─').count() >= FRAME_MIN)
    };
    // A framed field is the prompt row and each row down to the closing
    // frame line: a long line wraps onto more rows inside the frame.
    let closing = |row: usize| ((row + 1)..lines.len()).find(|&below| frame(below));
    (0..lines.len()).rev().find_map(|row| {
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

/// Read the input field from the screen.
pub fn field(screen: &vt100::Screen, profile: &Profile) -> Field {
    let (_, cols) = screen.size();
    let lines: Vec<String> = screen.rows(0, cols).collect();
    let found = locate(&lines, profile);
    let Some((first, end)) = found else {
        return Field::Absent;
    };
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
        return Field::Absent;
    }
    // A menu with a selected option shows on a different row: the menu, not
    // the field, has the focus, also when an empty framed row shows (#449).
    if lines
        .iter()
        .enumerate()
        .any(|(row, line)| row != first && menu_cursor(line, profile.prompt.as_str()))
    {
        return Field::Absent;
    }
    let skip = u16::try_from(profile.prompt.chars().count()).unwrap_or(u16::MAX);
    let visible = |row: usize, col: u16| {
        let row = u16::try_from(row).unwrap_or(u16::MAX);
        screen.cell(row, col).is_some_and(is_text)
    };
    let typed = (first..end).any(|row| {
        let from = if row == first { skip } else { 0 };
        (from..cols).any(|col| visible(row, col))
    });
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

/// How the first row of a field with text compares with a typed line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Typed {
    /// The row starts the line: at least the `[coor` header, or the whole
    /// line when it is shorter.
    Line,
    /// The row is a shorter start of the line, or empty: not yet a proof.
    Start,
    /// The row is not the start of the line: other text, for example of the
    /// user.
    Other,
}

/// The least number of characters that prove the typed line: `[coor`.
const PROOF_CHARS: usize = 5;

/// Compare the text of the first field row after the prompt with the typed
/// line (#476; the first part of #453). The row can show only the start of
/// a long line: the rest wraps onto the next rows.
pub fn typed(screen: &vt100::Screen, profile: &Profile, line: &str) -> Typed {
    let (_, cols) = screen.size();
    let lines: Vec<String> = screen.rows(0, cols).collect();
    let Some((first, _)) = locate(&lines, profile) else {
        return Typed::Start;
    };
    let skip = u16::try_from(profile.prompt.chars().count()).unwrap_or(u16::MAX);
    let width = cols.saturating_sub(skip);
    let row = screen.rows(skip, width).nth(first).unwrap_or_default();
    let (shown, want) = (row.trim(), line.trim());
    // A line longer than the first row can show as the paste mark of the
    // tool: a key of the user is still checked before the Enter.
    let long = want.chars().count() > usize::from(width);
    let mark = profile
        .paste_mark
        .as_deref()
        .filter(|mark| !mark.is_empty());
    if long && mark.is_some_and(|mark| shown.starts_with(mark)) {
        return Typed::Line;
    }
    if !want.starts_with(shown) {
        Typed::Other
    } else if shown.chars().count() >= want.chars().count().min(PROOF_CHARS) {
        Typed::Line
    } else {
        Typed::Start
    }
}

#[cfg(test)]
#[path = "screen_tests.rs"]
mod tests;
