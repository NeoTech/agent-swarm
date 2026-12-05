//! One line of the message feed of the terminal console (docs/console.md); Ratatui `Line` and `Span` public API.
use super::{
    colour::{self, Direction},
    extras,
    model::Model,
    view::{field, safe},
};
use ratatui::{
    style::Style,
    text::{Line, Span},
};
use serde_json::Value;

fn text(model: &Model, message: &Value) -> String {
    let body = field(message, "body");
    match message["kind"].as_str() {
        Some("lease") => {
            let event = &message["lease"];
            let action = event["op"]
                .as_str()
                .or_else(|| event["action"].as_str())
                .unwrap_or("");
            let verb = match action {
                "take" => "took",
                "release" => "released",
                "expire" => "expired",
                "renew" => "renewed",
                other => other,
            };
            if verb.is_empty() {
                return body;
            }
            // Issue #264: a release shows the reason of its holder.
            format!(
                "{verb} {}{}",
                event["key"]
                    .as_str()
                    .map_or_else(|| field(event, "key"), |key| model.shown_key(key)),
                super::churn::reason(event)
            )
        }
        // Issue #299: a word names the kind, so that colour is not the only sign.
        Some(kind @ ("command" | "event" | "ack")) => format!("{kind}: {body}"),
        _ => body,
    }
}

/// The marker, sequence, local time, sender, recipient and text of one message.
pub(super) fn line(model: &Model, message: &Value) -> Line<'static> {
    let direction = Direction::of(message, &model.me);
    let route = direction.style();
    // `all` keeps its own colour on a message that this console sent.
    let to = if message["to"] == "all" && direction == Direction::Sent {
        Direction::ToAll.style()
    } else {
        route
    };
    let span = |value: String, style: Style| Span::styled(safe(&value), style);
    Line::from(vec![
        span(
            format!(
                "{} {} · {} · {} → ",
                direction.marker(),
                message["seq"],
                extras::short_time(message["ts"].as_str().unwrap_or("")),
                model.display(message["from"].as_str().unwrap_or("")),
            ),
            route,
        ),
        span(model.display(message["to"].as_str().unwrap_or("")), to),
        Span::raw(" · "),
        span(text(model, message), colour::kind_style(message)),
    ])
}
