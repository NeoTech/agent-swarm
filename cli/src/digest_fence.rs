//! The fenced code blocks of a Markdown text for `coor digest` (NeoTech/agent-swarm#535), by the CommonMark spec ("Fenced code blocks"): a block ends only at a fence of the same character that is at least as long as its first fence and has no text after it.

/// The open fence: its character, its length and its indent in columns.
#[derive(Debug, Clone, Copy)]
struct Open {
    mark: char,
    length: usize,
    indent: usize,
}

/// The indent of a line in columns (a tab counts as 4).
pub(crate) fn columns(line: &str) -> usize {
    line.chars()
        .take_while(|c| matches!(c, ' ' | '\t'))
        .map(|c| if c == '\t' { 4 } else { 1 })
        .sum()
}

/// The fence at the start of a line, and the text after it.
fn fence(line: &str) -> Option<(Open, &str)> {
    let text = line.trim();
    let mark = text.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let rest = text.trim_start_matches(mark);
    let length = text.len() - rest.len();
    let indent = columns(line);
    (length >= 3).then_some((
        Open {
            mark,
            length,
            indent,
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
        match (open, fence(line)) {
            (Some(first), Some((this, rest))) => {
                // An indent of 4 columns or more is code, not the end, when
                // the block itself starts further to the left.
                let place = this.indent < 4 || this.indent <= first.indent;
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
            // Inline code is not a fence; a block with no end hides the rest.
            ("```x``` y\nb", vec!["```x``` y", "b"]),
            ("a\n~~~\nb", vec!["a"]),
        ] {
            assert_eq!(unfenced(text), want, "{text}");
        }
    }
}
