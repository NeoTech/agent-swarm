//! Read and acknowledge the durable inbox; wire contract in docs/console.md and RFC 9110; the `--jq` filter of #393 (output rules of `gh --jq`).
use crate::args::{no_value, settings_option, unknown, Word, Words};
use crate::jq::Jq;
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

/// The usage text of `coor inbox`.
pub const USAGE: &str = "Usage: coor inbox [--jq <expression>] [settings]\nPrint all unread messages, then acknowledge each page after output.\n  --jq <expression>  apply a jq expression to the JSON of each message and print\n                     each result on its own line, as 'gh --jq' does. A message\n                     with no result prints nothing and is still acknowledged.\n                     The filter runs on a whole page before its output: a filter\n                     that fails on a message exits 1, prints nothing of that\n                     page and leaves it unread. A bad expression exits 2 before\n                     any request. An inbox gap line goes to stderr with --jq\n";

/// Parse the words after `coor inbox`: the settings and `--jq` (#393). `None` means: print the help.
pub fn parse(args: &[String]) -> Result<Option<(settings::Overrides, Option<String>)>, CoorError> {
    let mut flags = settings::Overrides::default();
    let mut words = Words::new(args);
    let (mut help, mut jq) = (false, None);
    while let Some(word) = words.next() {
        let Word::Option(name, inline) = word else {
            return Err(CoorError::Usage(
                "coor inbox takes no positional arguments".into(),
            ));
        };
        match name.as_str() {
            "help" => {
                no_value(&name, &inline)?;
                help = true;
            }
            "jq" => crate::jq::option(&mut jq, &mut words, inline)?,
            _ if settings_option(&mut flags, &mut words, &name, inline.clone())? => {}
            _ => return Err(unknown("inbox", &name)),
        }
    }
    Ok((!help).then_some((flags, jq)))
}

/// Print one page, flush it, then acknowledge it. A failed output leaves it unread.
pub fn deliver(
    client: &http::Client,
    channel: &crate::channel::Channel,
    groups: &[String],
    out: &mut dyn Write,
) -> Result<usize, CoorError> {
    deliver_with(client, channel, groups, None, out)
}

/// `deliver` with the `--jq` filter of #393: the results of each message in place of its line.
/// The whole page is filtered before the first output, so a filter error leaves the page unread.
pub fn deliver_with(
    client: &http::Client,
    channel: &crate::channel::Channel,
    groups: &[String],
    jq: Option<&Jq>,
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
    let mut previous = 0;
    let mut text = String::new();
    for value in messages {
        let envelope = message::parse_envelope(value, channel).map_err(|_| invalid())?;
        if envelope.seq <= previous || envelope.seq > through {
            return Err(invalid());
        }
        previous = envelope.seq;
        match jq {
            Some(jq) => text.push_str(&jq.render(value).map_err(|err| {
                CoorError::Io(format!(
                    "{err} (on the message with seq {}; the page stays unread)",
                    envelope.seq
                ))
            })?),
            None => {
                text.push_str(&envelope.line);
                text.push('\n');
            }
        }
    }
    if !page["gap"].is_null() {
        // Do not mark an expired page read without a visible diagnostic. With --jq stdout has
        // only filter results, so the diagnostic goes to stderr.
        let gap = serde_json::json!({"inbox_gap": page["gap"]});
        if jq.is_some() {
            eprintln!("coor inbox: {}", crate::shown::shown(&gap.to_string()));
        } else {
            writeln!(out, "{gap}")
                .map_err(|_| CoorError::Io("cannot print the inbox gap".into()))?;
        }
    }
    out.write_all(text.as_bytes())
        .map_err(|_| CoorError::Io("cannot print the inbox".into()))?;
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
    let Some((flags, jq)) = parse(args)? else {
        return out
            .write_all(USAGE.as_bytes())
            .map_err(|_| CoorError::Io("cannot show inbox help".into()));
    };
    let jq = crate::jq::compile_option(jq.as_deref())?;
    let settings = settings::load(&flags, env)?;
    let token = credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint)?;
    let client = http::Client::new(&settings.endpoint, &settings.channel, &token);
    while deliver_with(
        &client,
        &settings.channel,
        &settings.groups,
        jq.as_ref(),
        out,
    )? == 100
    {}
    Ok(())
}
