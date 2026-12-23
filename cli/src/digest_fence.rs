//! The fenced code blocks, list marks and sentences of a Markdown text for `coor digest` (NeoTech/agent-swarm#535), by the CommonMark spec ("Fenced code blocks", "List items"): a block ends only at a fence of the same character that is at least as long as its first fence and has no text after it.

/// The open fence: its character, its length, its indent in columns, and
/// the column of the list item that it opens (0 for no list mark).
#[derive(Debug, Clone, Copy)]
struct Open {
    mark: char,
    length: usize,
    indent: usize,
    item: usize,
}

/// The column after the spaces and tabs at the start of `text`, when `text`
/// starts at column `start`. A tab goes to the next tab stop, a multiple of
/// 4 (CommonMark, "Tabs").
fn column_after(start: usize, text: &str) -> usize {
    text.chars()
        .take_while(|c| matches!(c, ' ' | '\t'))
        .fold(
            start,
            |at, c| if c == '\t' { at + 4 - at % 4 } else { at + 1 },
        )
}

/// The indent of a line in columns ([`column_after`] column 0).
pub(crate) fn columns(line: &str) -> usize {
    column_after(0, line)
}

/// The first list mark at the start of `text`, which starts at column `at`
/// (`-`, `*`, `+`, `1.`, `2)`): its length and the columns of the gap after
/// it. A mark needs a gap.
fn list_mark(text: &str, at: usize) -> Option<(usize, usize)> {
    let digits = text.len() - text.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let mark = if text.starts_with(['-', '*', '+']) {
        1
    } else if (1..=9).contains(&digits)
        && text
            .get(digits..)
            .is_some_and(|r| r.starts_with(['.', ')']))
    {
        digits + 1
    } else {
        return None;
    };
    let gap = text
        .get(mark..)
        .map(|rest| column_after(at + mark, rest) - at - mark)?;
    (gap > 0).then_some((mark, gap))
}

/// The text of a line after its list marks (`- `, `* `, `+ `, `1. `, `2) `,
/// also nested), and the content column of each list item that the marks
/// open, in order. A fence can open a list item (CommonMark, "List items").
fn list_items(line: &str) -> (&str, Vec<usize>) {
    let mut text = line.trim_start_matches([' ', '\t']);
    let mut at = columns(line);
    let mut items = Vec::new();
    while let Some((mark, gap)) = list_mark(text, at) {
        at += mark + gap;
        items.push(at);
        text = text
            .get(mark..)
            .unwrap_or("")
            .trim_start_matches([' ', '\t']);
    }
    (text, items)
}

/// The text of a line after its list marks ([`list_items`]), and the width
/// of those marks in columns.
pub(crate) fn after_list_marks(line: &str) -> (&str, usize) {
    let (text, items) = list_items(line);
    let width = items.last().map_or(0, |item| item - columns(line));
    (text, width)
}

/// True when a line is indented code: an indent of 4 columns or more, or a
/// list mark with 5 columns or more after it (`-     code`): such an item
/// starts with an indented code block (CommonMark, "List items").
pub(crate) fn indented_code(line: &str) -> bool {
    let mut text = line.trim_start_matches([' ', '\t']);
    let mut at = columns(line);
    if at >= 4 {
        return true;
    }
    while let Some((mark, gap)) = list_mark(text, at) {
        if gap >= 5 {
            return true;
        }
        at += mark + gap;
        text = text
            .get(mark..)
            .unwrap_or("")
            .trim_start_matches([' ', '\t']);
    }
    false
}

/// The text of a line after its list marks ([`after_list_marks`]) and the
/// other `marks` at its start, also when they alternate (`+ 1. `, `- **`).
pub(crate) fn after_marks<'a>(line: &'a str, marks: &[char]) -> &'a str {
    let mut line = line;
    loop {
        let next = after_list_marks(line).0.trim_start_matches(marks);
        if next.len() == line.len() {
            return line;
        }
        line = next;
    }
}

/// The text up to the end of its first sentence: a `.`, `;`, `!` or `?`
/// before a space or the end of the text. A period in a link
/// (`../pull/12`) does not end it.
pub(crate) fn first_sentence(text: &str) -> &str {
    let mut ends = text.char_indices().filter(|(at, c)| {
        matches!(c, '.' | ';' | '!' | '?')
            && text
                .get(at + 1..)
                .is_none_or(|after| after.is_empty() || after.starts_with(char::is_whitespace))
    });
    ends.next()
        .and_then(|(at, _)| text.get(..at))
        .unwrap_or(text)
}

/// Keep the content columns of the open list items up to date with an
/// own line: a text line left of an item ends it, and the list marks of the
/// line open new items. A blank line ends no item.
fn track_items(items: &mut Vec<usize>, line: &str) {
    if line.trim().is_empty() {
        return;
    }
    let at = columns(line);
    while items.last().is_some_and(|item| *item > at) {
        items.pop();
    }
    items.extend(list_items(line).1);
}

/// The fence at the start of a line, and the text after it. An opening
/// fence can follow list marks (`- ~~~text`) or be in the list item whose
/// content column is `item` (0 for none); a fence that ends a block cannot.
/// A line with 4 columns of indent more than `item` is indented code or
/// text, not an opening fence (CommonMark, "Fenced code blocks").
fn fence(line: &str, opening: bool, item: usize) -> Option<(Open, &str)> {
    if opening && columns(line) >= item + 4 {
        return None;
    }
    let (text, marks) = if opening {
        after_list_marks(line)
    } else {
        (line, 0)
    };
    let text = text.trim();
    let mark = text.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let rest = text.trim_start_matches(mark);
    let length = text.len() - rest.len();
    let indent = columns(line) + marks;
    let item = if marks > 0 { indent } else { item };
    (length >= 3).then_some((
        Open {
            mark,
            length,
            indent,
            item,
        },
        rest,
    ))
}

/// The lines of a text that are not in a fenced code block and are not a
/// fence. A block with no end goes to the end of the text.
pub(crate) fn unfenced(text: &str) -> Vec<&str> {
    let mut open: Option<Open> = None;
    let mut items = Vec::new();
    let mut out = Vec::new();
    for line in text.lines() {
        // A text line left of the list item of a block ends the item and
        // the block with it (CommonMark, "List items"); the line is then
        // read again outside the block.
        if open.is_some_and(|o| o.item > 0 && !line.trim().is_empty() && columns(line) < o.item) {
            open = None;
        }
        if open.is_none() {
            track_items(&mut items, line);
        }
        let item = items.last().copied().unwrap_or(0);
        match (open, fence(line, open.is_none(), item)) {
            (Some(first), Some((this, rest))) => {
                // An end fence can have up to 3 columns more than the list
                // item of the block (CommonMark, "Fenced code blocks"); more
                // is code, not the end, when the block starts further left.
                let place = this.indent < first.item + 4 || this.indent <= first.indent;
                if this.mark == first.mark
                    && this.length >= first.length
                    && rest.is_empty()
                    && place
                {
                    open = None;
                }
            }
            (Some(_), None) => {}
            // The info string of a backtick fence has no backtick: such a
            // line is inline code.
            (None, Some((this, rest))) if this.mark == '~' || !rest.contains('`') => {
                open = Some(this);
            }
            (None, _) => out.push(line),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_ends_only_at_a_fence_that_fits_its_first_fence() {
        for (text, want) in [
            ("a\n```\nx\n```\nb", vec!["a", "b"]),
            // The inner fences have a different character.
            ("~~~\n```\nx\n```\ny\n~~~\nb", vec!["b"]),
            ("```\n~~~\nx\n~~~\ny\n```\nb", vec!["b"]),
            // A shorter fence and a fence with text do not end the block.
            ("````\n```\nx\n```\ny\n````\nb", vec!["b"]),
            ("```\nx\n```text\ny\n```\nb", vec!["b"]),
            ("```\nx\n    ```\ny\n```\nb", vec!["b"]),
            // A longer fence ends it, and a block in a list item ends too.
            ("```\nx\n`````\nb", vec!["b"]),
            ("- a\n    ```text\n    x\n    ```\nb", vec!["- a", "b"]),
            // A fence can open a list item (review of PR #574).
            ("- ~~~text\n  x\n  ~~~\nb", vec!["b"]),
            ("1. ```\n   x\n   ```\nb", vec!["b"]),
            ("- - ```\n    x\n    ```\nb", vec!["b"]),
            // The end fence of a list item can have up to 3 columns more
            // than the item (second review of PR #574).
            ("- ~~~text\n  x\n    ~~~\nb", vec!["b"]),
            ("- ~~~text\n  x\n      ~~~\n  y", vec![]),
            // A text line left of the item ends the item and the block
            // (third review of PR #574); a blank line does not.
            ("- ~~~text\n  x\n      ~~~\nb", vec!["b"]),
            ("- ~~~text\n  x\n\nb", vec!["b"]),
            ("- ~~~\n  x\n- b", vec!["- b"]),
            ("- ~~~\n  x\n~~~\nb\n~~~\nc", vec!["c"]),
            ("- ~~~\n  x\n\n  y\n  ~~~\nb", vec!["b"]),
            // A fence on a continuation line of a list item belongs to the
            // item (fourth review of PR #574).
            ("- step\n  ~~~\n  x\n    ~~~\nb", vec!["- step", "b"]),
            ("- step\n  ~~~\n  x\n\nb", vec!["- step", "b"]),
            (
                "- a\n  - b\n  ~~~\n  x\n     ~~~\nc",
                vec!["- a", "  - b", "c"],
            ),
            (
                "- step\n\nb\n  ~~~\n  x\n    ~~~\nc",
                vec!["- step", "", "b"],
            ),
            // A tab after a list mark goes to the next tab stop (fourth
            // review of PR #574).
            ("-\t~~~\n    x\n    ~~~\nb", vec!["b"]),
            ("1.\t~~~text\n    x\n    ~~~\nb", vec!["b"]),
            // A fence with 4 columns of indent more than its list item is
            // indented code (fifth review of PR #574).
            ("    ~~~\nb", vec!["    ~~~", "b"]),
            ("\t```\nb", vec!["\t```", "b"]),
            ("- a\n\n      ~~~\n  b", vec!["- a", "", "      ~~~", "  b"]),
            ("- a\n   ~~~\n  b", vec!["- a"]),
            // A list mark with no space after it is text.
            ("-```\nb", vec!["-```", "b"]),
            // Inline code is not a fence; a block with no end hides the rest.
            ("```x``` y\nb", vec!["```x``` y", "b"]),
            ("a\n~~~\nb", vec!["a"]),
        ] {
            assert_eq!(unfenced(text), want, "{text}");
        }
    }

    #[test]
    fn indented_code_is_also_code_after_a_list_mark() {
        for line in ["    x", "\tx", "-     x", "2.      x", "- -     x"] {
            assert!(indented_code(line), "{line}");
        }
        for line in ["x", "- x", "-    x", "1. x", "   x", "-", "-\tx", "1.\tx"] {
            assert!(!indented_code(line), "{line}");
        }
    }
}
