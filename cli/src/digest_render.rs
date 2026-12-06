//! The text of `coor digest` (NeoTech/agent-swarm#351): one block for each PR that waits, with the prefilled `Maintainer:` line of NeoTech/Camcraft docs/process/merge.md ("The maintainer's word") and the merge-ready skill, step 3.

use crate::digest_eval::{Entry, Word};
use crate::error::one_line;
use crate::merge_audit::format_time;

/// The first line of a posted digest comment. A repeat `--post` edits the
/// comment of the same account that starts with it.
pub const POST_MARKER: &str = "<!-- coor-digest -->";
/// The longest title in the digest.
const TITLE_CHARS: usize = 72;

/// The `Maintainer:` line that approves a PR at this head, with the
/// decision and his words left for him.
pub fn maintainer_line(pr: u64, head: &str, now: i64) -> String {
    let date = format_time(now);
    let day = date.get(..10).unwrap_or(&date);
    format!("Maintainer: #{pr} · {head} · <decision> · \"<his words>\" · {day}")
}

/// A title on one line, cut to a fixed length. GitHub text is data: it
/// gets no control character into the output.
fn title(text: &str) -> String {
    let flat = one_line(text);
    if flat.chars().count() <= TITLE_CHARS {
        return flat;
    }
    let mut cut: String = flat.chars().take(TITLE_CHARS - 3).collect();
    cut.push_str("...");
    cut
}

fn short(sha: &str) -> &str {
    sha.get(..12).unwrap_or(sha)
}

/// What the `REVIEWED` mark covers, and what it does not.
pub const MARK_COVERS: &str = "REVIEWED: the counted reviews at the head, no open change request or finding, MERGEABLE, no block label, no failed or pending check. Not read: the author's quick gate, the label events, the review level rows. CI unknown (no check) is not a pass";

/// One block of three lines for each PR.
pub fn entry_block(entry: &Entry, now: i64) -> String {
    let pr = &entry.pr;
    let mark = if entry.reviewed() {
        "REVIEWED"
    } else {
        "wait    "
    };
    let priority = entry
        .priority
        .map_or_else(|| "P-".to_string(), |i| format!("P{}", i + 1));
    let reasons: Vec<String> = entry.reasons.iter().map(|r| r.word()).collect();
    let mut out = format!(
        "{mark} #{} {priority} {} · {} · waits: {}\n",
        pr.number,
        one_line(&pr.author),
        title(&pr.title),
        reasons.join(", ")
    );
    let mut detail = format!(
        "      head {} · reviews {}/{} at head",
        one_line(&pr.head),
        entry.counted.len(),
        entry.needed
    );
    if !entry.counted.is_empty() {
        let names: Vec<String> = entry
            .counted
            .iter()
            .map(|c| format!("{} {}", one_line(&c.agent), one_line(&c.url)))
            .collect();
        detail.push_str(&format!(": {}", names.join(", ")));
    }
    if !entry.old_reviews.is_empty() {
        let heads: Vec<&str> = entry.old_reviews.iter().map(|s| short(s)).collect();
        detail.push_str(&format!(" · reviewed at old head {}", heads.join(", ")));
    }
    detail.push_str(&format!(
        " · {} · CI {}",
        one_line(&pr.mergeable),
        pr.ci.word()
    ));
    match &entry.word {
        Word::OldHead(old) => detail.push_str(&format!(
            " · Maintainer: line is for old head {}: head moved, a new line is needed",
            short(old)
        )),
        Word::ForHead(decision) => detail.push_str(&format!(
            " · his word for this head (not a merge decision): \"{}\"",
            one_line(decision)
        )),
        Word::None | Word::Merge => {}
    }
    if !entry.reviewed() {
        detail.push_str(&format!(" · not reviewed: {}", entry.missing.join(", ")));
    }
    out.push_str(&detail);
    out.push('\n');
    out.push_str(&format!(
        "      {}\n",
        maintainer_line(pr.number, &one_line(&pr.head), now)
    ));
    out
}

/// The whole digest. `with_word` counts the PRs that have a `Maintainer:`
/// line with a merge decision for their head (they wait no more and are not
/// listed).
pub fn render(
    repo: &str,
    rules: &str,
    now: i64,
    entries: &[Entry],
    with_word: usize,
    notes: &[String],
) -> String {
    let reviewed = entries.iter().filter(|e| e.reviewed()).count();
    let mut out = format!(
        "coor digest of {repo} at {} (rules: {rules}; read-only)\n{} open PRs wait for the maintainer's word; {reviewed} marked REVIEWED. The mark is not a merge check.\n{MARK_COVERS}.\n",
        format_time(now),
        entries.len()
    );
    if with_word > 0 {
        out.push_str(&format!(
            "{with_word} more PRs have a Maintainer: line with a merge decision for their head and are not listed.\n"
        ));
    }
    for note in notes {
        out.push_str(&format!("note: {}\n", one_line(note)));
    }
    for entry in entries {
        out.push('\n');
        out.push_str(&entry_block(entry, now));
    }
    out
}

/// The comment body of `--post`: the marker, then the digest in a code
/// block. The fence is longer than each backtick run of the text.
pub fn post_body(digest: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for c in digest.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    let fence = "`".repeat((longest + 1).max(3));
    format!("{POST_MARKER}\n{fence}text\n{digest}{fence}\n")
}
