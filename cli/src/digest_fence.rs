//! The fenced code blocks, list marks and sentences of a Markdown text for `coor digest` (NeoTech/agent-swarm#535, #616), by the CommonMark spec ("Tabs", "Fenced code blocks", "List items"). Only a fence at the left edge is read; each other block form that can hide a line makes the text unclear, and the readers then fail closed.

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

/// A fence at the start of `text`: its character, its length and the text
/// after it. The info string of a backtick fence has no backtick: such a
/// line is inline code (CommonMark, "Fenced code blocks").
fn fence(text: &str) -> Option<(char, usize, &str)> {
    let mark = text.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let rest = text.trim_start_matches(mark);
    let length = text.len() - rest.len();
    let inline = mark == '`' && rest.contains('`');
    (length >= 3 && !inline).then_some((mark, length, rest))
}

/// The lines of a text as the digest readers take them (#616).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Blocks<'a> {
    /// True when the place of each line is clear: each fence is at the left
    /// edge and has an end with only spaces and tabs after it, no line
    /// starts with a tab (also after its list and quote marks), no HTML
    /// comment goes over more than one line, and no carriage return stands
    /// alone.
    /// A fence in a list item, in a quote or after an indent, a tab and a
    /// comment block can hide a line or show one that is code. The readers
    /// read no clean verdict, merge word or green record from an unclear
    /// text.
    pub sure: bool,
    /// The lines outside the fenced code blocks of a sure text, and not the
    /// fences. Each line of an unclear text ([`all_lines`], also split at a
    /// carriage return alone): in doubt, a hold or a fail in a block still
    /// counts.
    pub lines: Vec<&'a str>,
}

/// The lines of a text, split at a line feed, a carriage return and line
/// feed, and a carriage return alone (CommonMark, "Characters and lines").
fn all_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().flat_map(|line| line.split('\r'))
}

/// Read the blocks of a text ([`Blocks`]).
pub(crate) fn blocks(text: &str) -> Blocks<'_> {
    let mut open: Option<(char, usize)> = None;
    // A carriage return alone also ends a line in CommonMark ("Characters
    // and lines"); `str::lines` does not split there.
    let mut sure = !text.replace("\r\n", "\n").contains('\r');
    let mut out = Vec::new();
    for line in text.lines() {
        let lead = after_marks(line, &['>', ' ', '\t']);
        if let Some((mark, length)) = open {
            // Only a fence of the same character, as long or longer, with only
            // spaces and tabs after it can end the block; it must be at the
            // left edge. Other white space after it is unclear.
            let end = fence(line.trim_start())
                .filter(|(m, l, rest)| *m == mark && *l >= length && rest.trim().is_empty());
            if let Some((_, _, rest)) = end {
                if line.starts_with(mark) && rest.trim_matches([' ', '\t']).is_empty() {
                    open = None;
                } else {
                    sure = false;
                }
            }
            continue;
        }
        let marks = line.get(..line.len() - lead.len()).unwrap_or("");
        let comment = line
            .rfind("<!--")
            .is_some_and(|at| !line.get(at..).is_some_and(|rest| rest.contains("-->")));
        if marks.contains('\t') || comment {
            sure = false;
        }
        match fence(lead) {
            Some((mark, length, _)) if marks.is_empty() => open = Some((mark, length)),
            Some(_) => {
                sure = false;
                out.push(line);
            }
            None => out.push(line),
        }
    }
    if open.is_some() {
        sure = false;
    }
    let lines = if sure { out } else { all_lines(text).collect() };
    Blocks { sure, lines }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sure(text: &str) -> Vec<&str> {
        let read = blocks(text);
        assert!(read.sure, "{text}");
        read.lines
    }

    #[test]
    fn a_block_at_the_left_edge_ends_only_at_a_fence_that_fits_it() {
        for (text, want) in [
            ("a\n```\nx\n```\nb", vec!["a", "b"]),
            // The inner fences have a different character.
            ("~~~\n```\nx\n```\ny\n~~~\nb", vec!["b"]),
            ("```\n~~~\nx\n~~~\ny\n```\nb", vec!["b"]),
            // A shorter fence and a fence with text do not end the block.
            ("````\n```\nx\n```\ny\n````\nb", vec!["b"]),
            ("```\nx\n```text\ny\n```\nb", vec!["b"]),
            // A longer fence ends it; inline code is not a fence.
            ("```\nx\n`````\nb", vec!["b"]),
            ("```x``` y\nb", vec!["```x``` y", "b"]),
            // A list mark with no space after it is text.
            ("-```\nb", vec!["-```", "b"]),
            (
                "<!-- pr-reviewer: x -->\nb",
                vec!["<!-- pr-reviewer: x -->", "b"],
            ),
        ] {
            assert_eq!(sure(text), want, "{text}");
        }
    }

    #[test]
    fn each_other_block_form_that_can_hide_a_line_is_unclear() {
        for text in [
            // A fence in a list item, on a continuation line, in a quote or
            // after an indent (#616 rows 1, 2 and 4).
            "- ~~~text\n  x\n  ~~~\nb",
            "- step\n  ~~~\n  x\n\nb",
            "1. ```\n   x\n   ```\nb",
            "> ```\n> x\n> ```",
            "    ~~~\nb",
            "   ~~~\nb\n~~~",
            // An end fence with an indent can end the block.
            "```\nx\n  ```\nb\n```",
            // A tab in the marks of a line, a block with no end and a comment
            // over more than one line.
            "-\t~~~\n    x\n    ~~~\nb",
            "\tx",
            "- \tx",
            "a\n~~~\nb",
            "<!--\nb\n-->",
            // White space other than a space or a tab after an end fence,
            // and a carriage return alone (PR #618 review).
            "~~~\nx\n~~~\u{00A0}\nb",
            "Example:\r~~~\nb",
        ] {
            let read = blocks(text);
            assert!(!read.sure, "{text}");
            assert_eq!(read.lines, all_lines(text).collect::<Vec<_>>(), "{text}");
        }
        // An unclear text also gives a line at each carriage return alone.
        assert_eq!(blocks("a\rb\r\nc").lines, vec!["a", "b", "c"]);
        // A tab in a block or later in a line is clear.
        assert_eq!(sure("```\n\tx\n```\na\tb"), vec!["a\tb"]);
        assert_eq!(sure("````\n  ```\n````\nb"), vec!["b"]);
        // CR LF line ends and spaces or tabs after an end fence are clear.
        assert_eq!(sure("```\r\nx\r\n``` \t\r\nb\r\n"), vec!["b"]);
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
