//! The state and the text of the input field of a wrapped tool, read from a screen model (NeoTech/agent-swarm#446, #451, #453, #476, #483, #521); the claude profile is from screens of Claude Code 2.1.346, recorded on 2026-12-12 and 2026-12-13; the codex profile is the one used live on codex-cli 0.179 (#521).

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
    /// True when the tool shows a suggestion of a next prompt as dim text in
    /// the empty field, and a typed character replaces it (Claude Code:
    /// `yes, write the tests`, #483). A field with dim text and no other
    /// text then counts as empty for typing. The text that `read` gives
    /// keeps the dim text, so the check before Enter still sees it.
    pub dim_is_suggestion: bool,
    /// The start of the mark that the tool shows in the field in place of a
    /// long typed text, as of a paste (Claude Code: `[Pasted text #1 +3
    /// lines]`, #476). `None`: the tool shows the text itself.
    pub paste_mark: Option<String>,
    /// True when a line can go to the tool as a bracketed paste while the
    /// tool has mode 2004 on (#585). False: a line always goes as keys.
    pub bracketed_paste: bool,
}

impl Profile {
    /// The built-in profile of a tool. `None`: the tool has no profile, so
    /// `coor wrap` types nothing.
    pub fn built_in(tool: &str) -> Option<Profile> {
        match tool {
            "claude" => Some(claude()),
            "codex" => Some(codex()),
            _ => None,
        }
    }
}

/// The built-in profile of Claude Code.
fn claude() -> Profile {
    Profile {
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
        paste_mark: Some(CLAUDE_PASTE_MARK.into()),
        // Recorded on 2026-12-13 (#483): the prompt suggestion is dim, a
        // typed character replaces it, and Enter does not submit it.
        dim_is_suggestion: true,
        // Measured with 2.1.354 to 2.1.356 (#585): fast keys leave old
        // text behind the paste mark, a bracketed paste does not.
        bracketed_paste: true,
    }
}

/// The built-in profile of the Codex CLI (#521): the `[wrap.tool.codex]`
/// profile that runs live on codex-cli 0.179 since 2026-12-19. The composer
/// is a `›` row between two frame lines, its placeholder is dim, it stays
/// while Codex works on a turn, and Enter during a turn gives the text to
/// that turn. No dialog text is known from a recorded screen: a numbered
/// menu with the `›` cursor holds the lines (`menu_cursor`).
fn codex() -> Profile {
    Profile {
        name: "codex".into(),
        prompt: "›".into(),
        framed: true,
        dialog: Vec::new(),
        input_when_busy: true,
        hint: Vec::new(),
        // The placeholder `Ask Codex to do anything` is dim, and a typed
        // character replaces it.
        dim_is_suggestion: true,
        paste_mark: None,
        // The live profile types keys; a bracketed paste was not measured.
        bracketed_paste: false,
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
    /// The field shows and has no text (a dim text that matches a hint of
    /// the profile is not text, and with `dim_is_suggestion` no dim text
    /// is).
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
        let shown: Vec<&vt100::Cell> = cells
            .filter(|cell| cell.contents().chars().any(|c| !c.is_whitespace()))
            .collect();
        let text = shown.iter().filter(|cell| !cell.dim()).count();
        let dim = shown.len() - text;
        let form = if frame {
            "frame".to_string()
        } else if shown.is_empty() {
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
/// profile (#451): a tool or theme can draw text of the user dim. With
/// `dim_is_suggestion`, dim text alone is a suggestion of the tool and the
/// field is empty (#483). A field with text gives all its text, also a dim
/// text that matches a hint or that is a suggestion.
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
    let hint = !dim.is_empty()
        && (profile.dim_is_suggestion || profile.hint.iter().any(|h| matches(h, &dim)));
    // For the state, a hint (or a suggestion, #483) is not text and each
    // other dim text is text.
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

/// Compare the field text with the typed line, both as `visible` gives
/// them. The one compare for the Enter and for a late Enter (#453, #476).
/// A field text that is one paste mark of the profile (it starts with the
/// mark and its first `]` is its last character) is the typed line: a typed
/// line starts with `[coor`, never with the mark, and a paste of the user is
/// a key, so it stops the Enter before this compare. Other text after the
/// mark, also dim text (#451), makes it other text.
pub fn compare(shown: &str, line: &str, paste_mark: Option<&str>) -> Typed {
    let mark = paste_mark.map(visible).filter(|mark| !mark.is_empty());
    let one_mark = |mark: &String| {
        shown
            .strip_prefix(mark.as_str())
            .is_some_and(|rest| rest.find(']').is_some_and(|end| end + 1 == rest.len()))
    };
    let pasted = mark.is_some_and(|mark| one_mark(&mark) && !line.starts_with(&mark));
    if shown == line || pasted {
        Typed::Line
    } else if line.starts_with(shown) {
        Typed::Start
    } else {
        Typed::Other
    }
}

#[cfg(test)]
#[path = "screen_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "screen_suggestion_tests.rs"]
mod suggestion_tests;

#[cfg(test)]
#[path = "screen_codex_tests.rs"]
mod codex_tests;
