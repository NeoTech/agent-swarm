//! Console traffic counters from the snapshot contract in docs/console.md.
use super::{
    model::Model,
    view::{field, safe},
};

pub(super) fn traffic_lines(model: &Model) -> Vec<String> {
    let mut lines = vec![format!(
        "Open streams {} | connected agents {}",
        model.data["metrics"]["gauges"]["open_streams"],
        model.data["metrics"]["gauges"]["connected_agents"]
    )];
    for (name, data) in [
        ("channel", &model.data["metrics"]),
        ("unattributed HTTP", &model.data["http"]),
    ] {
        lines.push(format!(
            "{name} | hour starts {}",
            field(data, "hour_start")
        ));
        if let Some(counters) = data["counters"].as_object() {
            for (key, value) in counters {
                lines.push(format!(
                    "{} | hour {} | total {}",
                    safe(key),
                    value["hour"],
                    value["total"]
                ));
            }
        }
    }
    lines
}
