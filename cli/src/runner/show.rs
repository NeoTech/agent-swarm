//! The text output of `coor runner` (NeoTech/agent-swarm#304). No line has a secret: the broker sends none in these answers.

use super::broker::{Changed, Host, List, Row, Settings};

/// A list for a person, safe for a terminal.
fn joined(labels: &[String]) -> String {
    if labels.is_empty() {
        return "none".into();
    }
    crate::error::one_line(&labels.join(","))
}

fn clean(text: &str) -> String {
    crate::error::one_line(text)
}

pub(super) fn settings(settings: &Settings) -> String {
    let creator = match &settings.creator {
        Some(creator) => clean(creator),
        None => "none (runner enrolment is off)".into(),
    };
    format!(
        "Creating agent: {creator}\nLabels: {}\nProtected labels: {}\nLabel events: {}\nLimits: {} for each host, {} for the channel, {} new runners of one host in one hour\nGitHub: {}\n",
        joined(&settings.labels),
        joined(&settings.protected_labels),
        joined(&settings.label_events),
        settings.max_per_host,
        settings.max_per_channel,
        settings.creates_per_hour,
        if settings.wide_permission {
            "repository runners with the wide permission Administration (write)".into()
        } else {
            format!("organization runner group {}", settings.runner_group_id)
        }
    )
}

pub(super) fn host(host: &Host) -> String {
    let mut line = format!(
        "host {}: {}, labels {}",
        clean(&host.host),
        clean(&host.state),
        joined(&host.labels)
    );
    if !host.protected_labels.is_empty() {
        line.push_str(&format!(", protected {}", joined(&host.protected_labels)));
    }
    if let Some(max) = host.max {
        line.push_str(&format!(", max {max}"));
    }
    if let Some(end) = &host.expires_at {
        line.push_str(&format!(", until {}", clean(end)));
    }
    format!("{line}, fingerprint {}\n", clean(&host.fingerprint))
}

pub(super) fn hosts(list: &List) -> String {
    if list.hosts.is_empty() {
        return "The channel has no runner host.\n".into();
    }
    list.hosts.iter().map(host).collect()
}

fn runner(row: &Row) -> String {
    let mut line = format!(
        "runner {} of {}: {}",
        clean(&row.name),
        clean(&row.host),
        clean(&row.state)
    );
    for part in [&row.outcome, &row.code].into_iter().flatten() {
        line.push_str(&format!(" {}", clean(part)));
    }
    if row.state == "ended" && !row.clean {
        line.push_str(" (not yet deleted on GitHub)");
    }
    format!("{line}, labels {}\n", joined(&row.labels))
}

pub(super) fn list(list: &List) -> String {
    let mut text = settings(&list.settings);
    text.push_str("\nHosts:\n");
    text.push_str(&hosts(list));
    text.push_str("\nRunners of coor:\n");
    if list.runners.is_empty() {
        text.push_str("none\n");
    }
    text.extend(list.runners.iter().map(runner));
    match &list.github.at {
        None => text.push_str("\nRunners on GitHub: not read yet (coor runner serve reads them)\n"),
        Some(at) => {
            text.push_str(&format!("\nRunners on GitHub at {}:\n", clean(at)));
            for row in &list.github.runners {
                text.push_str(&format!(
                    "{}: {}{}, labels {}\n",
                    clean(&row.name),
                    clean(&row.status),
                    if row.busy { " busy" } else { "" },
                    joined(&row.labels)
                ));
            }
        }
    }
    text
}

pub(super) fn label_change(name: &str, row: &Changed) -> String {
    let labels = |list: &Option<Vec<String>>| joined(list.as_deref().unwrap_or_default());
    format!("{name}: {} -> {}\n", labels(&row.old), labels(&row.new))
}

/// Why a label change failed, with the next step.
pub(super) fn label_failure(name: &str, row: &Changed) -> String {
    let code = clean(row.code.as_deref().unwrap_or("unknown"));
    let help = match code.as_str() {
        "unknown_runner" => "the repository has no runner of this name; see coor runner list",
        "label_protected" => "the runner has a protected label, so the change needs the role admin",
        "label_not_allowed" => {
            "the change touches a label that is not in the labels of the channel settings"
        }
        "unknown" => "the creating agent did not report the end; look at coor runner list",
        "no_creator" => {
            "the creating agent did not take the order: coor runner serve must run there"
        }
        _ => "coor runner serve shows the reason",
    };
    format!("the labels of {name} did not change: {code} ({help})")
}
