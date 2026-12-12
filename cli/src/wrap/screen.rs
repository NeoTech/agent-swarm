//! The state and the text of the input field of a wrapped tool, read from a screen model (NeoTech/agent-swarm#446, #451); the claude profile is from screens of Claude Code 2.1.346, recorded on 2026-12-12.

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
    /// The hint texts of an empty field (#451). Dim text in the field is
    /// text of the field, except when it matches one of these. `*` matches
    /// any text.
    pub hint: Vec<String>,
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
            // The two dim hints of the recorded screens (screen_tests.rs).
            hint: vec![
                "Try \"*\"".into(),
                "Press up to edit queued messages".into(),
            ],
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
    /// The field shows and has no text (a dim text that matches a hint of
    /// the profile is not text).
    Empty,
    /// The field shows and has text, on one row or on more rows (a long
    /// line that wraps, or an input of several lines).
    Text,
    /// No input field shows: a dialog, a menu or a different screen.
    Absent,
}

/// The least number of `─` characters of a frame line.
const FRAME_MIN: usize = 10;

/// True for a cell with visible text, also dim text.
pub fn is_text(cell: &vt100::Cell) -> bool {
    cell.contents().chars().any(|c| !c.is_whitespace())
}

/// The text with no whitespace: the form that `read` gives and that a
/// typed line is compared in. The tool can wrap a long line at a space and
/// indent the next row, so only the visible characters are compared.
pub fn visible(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

/// True when the visible characters of `text` match `pattern`. A `*` of the
/// pattern matches any text, also none.
pub fn matches(pattern: &str, text: &str) -> bool {
    let pattern = visible(pattern);
    let text = visible(text);
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = text.strip_prefix(first) else {
        return false;
    };
    let parts: Vec<&str> = parts.collect();
    let Some((last, middle)) = parts.split_last() else {
        // No `*`: the whole text.
        return rest.is_empty();
    };
    for part in middle {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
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

/// Read the input field from the screen.
pub fn field(screen: &vt100::Screen, profile: &Profile) -> Field {
    read(screen, profile).0
}

/// Read the input field and its text with no whitespace (`visible`) from the
/// screen. The text is empty for an empty field and when no field shows. Dim
/// text is text, except when all dim text of the field matches a hint of the
/// profile (#451): a tool or theme can draw text of the user dim. A field
/// with text gives all its text, also a dim text that matches a hint.
pub fn read(screen: &vt100::Screen, profile: &Profile) -> (Field, String) {
    let Some((first, end)) = focused(screen, profile) else {
        return (Field::Absent, String::new());
    };
    let cols = screen.size().1;
    let skip = u16::try_from(profile.prompt.chars().count()).unwrap_or(u16::MAX);
    // The text of the field in order: all of it, and the parts that are
    // dim and not dim.
    let (mut all, mut dim, mut bright) = (String::new(), String::new(), String::new());
    for row in first..end {
        let from = if row == first { skip } else { 0 };
        let row = u16::try_from(row).unwrap_or(u16::MAX);
        for cell in (from..cols).filter_map(|col| screen.cell(row, col)) {
            let text = visible(cell.contents());
            if cell.dim() { &mut dim } else { &mut bright }.push_str(&text);
            all.push_str(&text);
        }
    }
    let hint = !dim.is_empty() && profile.hint.iter().any(|h| matches(h, &dim));
    // For the state, a hint is not text and each other dim text is text.
    // The text that `read` gives keeps all of it, the hint too: the check
    // before Enter cannot tell a hint from dim text of the user that has
    // the form of a hint, so it must see both (review of PR #471).
    let state = if !(if hint { &bright } else { &all }).is_empty() {
        Field::Text
    } else if end - first == 1 {
        Field::Empty
    } else {
        // Empty rows below the prompt: not the field of one line that the
        // profile knows.
        Field::Absent
    };
    let text = if state == Field::Text {
        all
    } else {
        String::new()
    };
    (state, text)
}

#[cfg(test)]
#[path = "screen_tests.rs"]
mod tests;
