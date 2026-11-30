//! Read and acknowledge the durable inbox; wire contract in docs/console.md and RFC 9110.
use crate::args::{no_value, settings_option, unknown, Word, Words};
use crate::{credentials, error::CoorError, http, message, settings};
use std::io::Write;

pub(crate) fn options(
    args: &[String],
    name: &str,
) -> Result<Option<settings::Overrides>, CoorError> {
    let mut flags = settings::Overrides::default();
    let mut words = Words::new(args);
    let mut help = false;
    while let Some(word) = words.next() {
        let Word::Option(name_flag, inline) = word else {
            return Err(CoorError::Usage(format!(
                "coor {name} takes no positional arguments"
            )));
        };
        if name_flag == "help" {
            no_value(&name_flag, &inline)?;
            help = true;
        } else if !settings_option(&mut flags, &mut words, &name_flag, inline)? {
            return Err(unknown(name, &name_flag));
        }
    }
    Ok((!help).then_some(flags))
}

/// Print one page, flush it, then acknowledge it. A failed output leaves it unread.
pub fn deliver(
    client: &http::Client,
    channel: &crate::channel::Channel,
    groups: &[String],
    out: &mut dyn Write,
) -> Result<usize, CoorError> {
    let query = if groups.is_empty() {
        String::new()
    } else {
        format!(
            "?{}",
            groups
                .iter()
                .map(|g| format!("group={g}"))
                .collect::<Vec<_>>()
                .join("&")
        )
    };
    let page = client.get_json(&format!("inbox{query}"))?;
    let invalid = || CoorError::Protocol("invalid inbox response".into());
    let messages = page["messages"].as_array().ok_or_else(invalid)?;
    let through = page["through"]
        .as_u64()
        .filter(|n| *n <= message::MAX_SEQ)
        .ok_or_else(invalid)?;
    if !page["gap"].is_null() {
        // Do not mark an expired page read without a visible diagnostic.
        writeln!(out, "{}", serde_json::json!({"inbox_gap": page["gap"]}))
            .map_err(|_| CoorError::Io("cannot print the inbox gap".into()))?;
    }
    let mut previous = 0;
    let mut lines = Vec::new();
    for value in messages {
        let envelope = message::parse_envelope(value, channel).map_err(|_| invalid())?;
        if envelope.seq <= previous || envelope.seq > through {
            return Err(invalid());
        }
        previous = envelope.seq;
        lines.push(envelope.line);
    }
    for line in lines {
        writeln!(out, "{line}").map_err(|_| CoorError::Io("cannot print the inbox".into()))?;
    }
    out.flush()
        .map_err(|_| CoorError::Io("cannot flush the inbox".into()))?;
    client.post_json("inbox", &serde_json::json!({"through": through}))?;
    Ok(messages.len())
}

pub fn run(
    args: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    out: &mut dyn Write,
) -> Result<(), CoorError> {
    let Some(flags) = options(args, "inbox")? else {
        return out.write_all(b"Usage: coor inbox [settings]\nPrint all unread messages, then acknowledge each page after output.\n").map_err(|_| CoorError::Io("cannot show inbox help".into()));
    };
    let settings = settings::load(&flags, env)?;
    let token = credentials::load_channel(&settings.home, &settings.channel)?;
    let client = http::Client::new(&settings.endpoint, &settings.channel, &token);
    while deliver(&client, &settings.channel, &settings.groups, out)? == 100 {}
    Ok(())
}
