//! The report of `coor agent soak` (NeoTech/agent-swarm#328): the text of one [`Soak`] check, with the `PASS` or `FAIL` line last.

use super::soak::Soak;

/// RFC 3339 text of a time.
pub fn time(seconds: i64) -> String {
    jiff::Timestamp::from_second(seconds)
        .map(|t| t.strftime("%Y-%m-%dT%H:%M:%SZ").to_string())
        .unwrap_or_else(|_| seconds.to_string())
}

/// `3h 07m`.
pub fn span(seconds: i64) -> String {
    let minutes = seconds.max(0) / 60;
    format!("{}h {:02}m", minutes / 60, minutes % 60)
}

/// The report of the check. The last line is `PASS: ...` or `FAIL: ...`.
pub fn report(name: &str, hours: u64, soak: &Soak) -> String {
    let mut text = format!(
        "agent {name}: soak check of {hours} h, {} to {}\n",
        time(soak.from),
        time(soak.to)
    );
    match (soak.first, soak.last) {
        (Some(first), Some(last)) => text.push_str(&format!(
            "loop.log: records from {} to {}; longest silence in the window {}\n",
            time(first),
            time(last),
            span(soak.silence)
        )),
        _ => text.push_str("loop.log: no record\n"),
    }
    text.push_str(&format!(
        "loop starts in the window: {} ({} by the service after an error or a crash)\n",
        soak.starts, soak.restarts
    ));
    let tools = if soak.tools.is_empty() {
        "-".to_string()
    } else {
        soak.tools.iter().cloned().collect::<Vec<_>>().join(", ")
    };
    text.push_str(&format!(
        "sessions in the window: {} (tool {tools}), {} with RESULT: DONE\n",
        soak.sessions, soak.done
    ));
    for problem in &soak.problems {
        text.push_str(&format!("problem: {problem}\n"));
    }
    if soak.problems.is_empty() {
        text.push_str(&format!(
            "PASS: agent {name} ran {hours} h with no manual step\n"
        ));
    } else {
        text.push_str(&format!(
            "FAIL: agent {name}: {} problems\n",
            soak.problems.len()
        ));
    }
    text
}
