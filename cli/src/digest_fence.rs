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

/// The indent of a line in columns (a tab counts as 4).
pub(crate) fn columns(line: &str) -> usize {
    line.chars()
        .take_while(|c| matches!(c, ' ' | '\t'))
        .map(|c| if c == '\t' { 4 } else { 1 })
        .sum()
}

/// The first list mark at the start of `text` (`-`, `*`, `+`, `1.`, `2)`):
/// its length and the columns of the gap after it. A mark needs a gap.
fn list_mark(text: &str) -> Option<(usize, usize)> {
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
    let gap = text.get(mark..).map(columns)?;
    (gap > 0).then_some((mark, gap))
}

/// The text of a line after its list marks (`- `, `* `, `+ `, `1. `, `2) `,
/// also nested), and the width of those marks in columns. A fence can open
/// a list item (CommonMark, "List items").
pub(crate) fn after_list_marks(line: &str) -> (&str, usize) {
    let mut text = line.trim_start_matches([' ', '\t']);
    let mut width = 0;
    while let Some((mark, gap)) = list_mark(text) {
        width += mark + gap;
        text = text
            .get(mark..)
            .unwrap_or("")
            .trim_start_matches([' ', '\t']);
    }
    (text, width)
}

/// True when a line is indented code: an indent of 4 columns or more, or a
/// list mark with 5 columns or more after it (`-     code`): such an item
/// starts with an indented code block (CommonMark, "List items").
pub(crate) fn indented_code(line: &str) -> bool {
    let mut text = line.trim_start_matches([' ', '\t']);
    if columns(line) >= 4 {
        return true;
    }
    while let Some((mark, gap)) = list_mark(text) {
        if gap >= 5 {
            return true;
        }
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

/// The fence at the start of a line, and the text after it. An opening
/// fence can follow list marks (`- ~~~text`); a fence that ends a block
/// cannot.
fn fence(line: &str, opening: bool) -> Option<(Open, &str)> {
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
    let item = if marks > 0 { indent } else { 0 };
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
    let mut out = Vec::new();
    for line in text.lines() {
        // A text line left of the list item that a fence opened ends the
        // item and the block with it (CommonMark, "List items"); the line is
        // then read again outside the block.
        if open.is_some_and(|o| o.item > 0 && !line.trim().is_empty() && columns(line) < o.item) {
            open = None;
        }
        match (open, fence(line, open.is_none())) {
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
        for line in ["x", "- x", "-    x", "1. x", "   x", "-"] {
            assert!(!indented_code(line), "{line}");
        }
    }
}
