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

/// The least number of `─` characters of a frame line.
const FRAME_MIN: usize = 10;

/// True for a cell with visible text. A dim hint text is not text.
pub fn is_text(cell: &vt100::Cell) -> bool {
    !cell.dim() && cell.contents().chars().any(|c| !c.is_whitespace())
}

/// Read the input field from the screen.
pub fn field(screen: &vt100::Screen, profile: &Profile) -> Field {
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
    let found = (0..usize::from(rows)).rev().find_map(|row| {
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
    });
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

#[cfg(test)]
#[path = "screen_tests.rs"]
mod tests;
