//! The admin commands of `coor runner`: the settings of the channel, the approval of a host, the grant of a protected label and the revoke (decisions D3 and D6 of docs/decisions/304-runner-enrolment.md); NeoTech/agent-swarm#304.

use std::io::Write;

use serde_json::{json, Value};

use super::broker::{self, Broker};
use super::{host_name, show, Context};
use crate::error::CoorError;

const RISK: &str = "\
The wide permission is the GitHub permission Administration (write). The token
of the creating agent can then also delete the repository and change its branch
protection. Use it only when the repository belongs to a personal account, or
when its organization has no runner groups. Use a fine-grained token for this
one repository, with an end date, under an OS user that runs nothing else.
";

/// The options of `config` as fields of the settings of the broker.
fn changes(
    context: &Context,
    diag: &mut dyn Write,
) -> Result<serde_json::Map<String, Value>, CoorError> {
    let args = &context.args;
    for (one, other) in [
        ("off", "creator"),
        ("wide-permission", "no-wide-permission"),
    ] {
        if args.has(one) && args.has(other) {
            return Err(CoorError::Usage(format!(
                "--{one} and --{other} do not go together"
            )));
        }
    }
    let mut set = serde_json::Map::new();
    if args.has("off") {
        set.insert("creator".into(), Value::Null);
    }
    if let Some(creator) = args.text("creator") {
        set.insert("creator".into(), creator.into());
    }
    for (option, field) in [
        ("labels", "labels"),
        ("protected", "protected_labels"),
        ("label-events", "label_events"),
    ] {
        if let Some(list) = args.list(option)? {
            set.insert(field.into(), list.into());
        }
    }
    for (option, field) in [
        ("max-per-host", "max_per_host"),
        ("max-per-channel", "max_per_channel"),
        ("creates-per-hour", "creates_per_hour"),
        ("runner-group", "runner_group_id"),
    ] {
        if let Some(number) = args.number(option)? {
            set.insert(field.into(), number.into());
        }
    }
    if args.has("wide-permission") {
        let name = context.settings.channel.as_str();
        let confirmed = args
            .text("confirm")
            .is_some_and(|given| given.eq_ignore_ascii_case(name));
        if !confirmed {
            let _ = diag.write_all(RISK.as_bytes());
            return Err(CoorError::Usage(format!(
                "the wide permission needs the name of the repository again: add --confirm {name}"
            )));
        }
        set.insert("wide_permission".into(), true.into());
    } else if args.has("no-wide-permission") {
        set.insert("wide_permission".into(), false.into());
    }
    Ok(set)
}

pub(super) fn config(context: &Context, diag: &mut dyn Write) -> Result<String, CoorError> {
    let set = changes(context, diag)?;
    let settings = if set.is_empty() {
        broker::list(&context.any()?)?.settings
    } else {
        let mut answer = context.admin()?.call(json!({"op": "config", "set": set}))?;
        broker::read(answer["settings"].take())?
    };
    Ok(show::settings(&settings))
}

pub(super) fn approve(context: &Context) -> Result<String, CoorError> {
    let (host, print) = (host_name(context)?, context.fingerprint("fingerprint")?);
    let args = &context.args;
    let mut order = json!({"op": "approve", "host": host, "fingerprint": print});
    order["labels"] = args.list("labels")?.unwrap_or_default().into();
    for option in ["max", "days"] {
        if let Some(number) = args.number(option)? {
            order[option] = number.into();
        }
    }
    let answer: broker::Host = broker::read(context.admin()?.call(order)?)?;
    Ok(format!(
        "{}The creating agent must also trust this key: coor runner pin {host} --fingerprint {print}\n",
        show::host(&answer)
    ))
}

pub(super) fn grant(context: &Context) -> Result<String, CoorError> {
    let order = json!({
        "op": "grant",
        "host": host_name(context)?,
        "label": context.args.needed("label")?.to_ascii_lowercase(),
    });
    let answer: broker::Host = broker::read(context.admin()?.call(order)?)?;
    Ok(show::host(&answer))
}

pub(super) fn revoke(context: &Context) -> Result<String, CoorError> {
    let reason = crate::args::reason(context.args.needed("reason")?.into())?;
    let host = host_name(context)?;
    context
        .admin()?
        .call(json!({"op": "revoke", "host": host, "reason": reason}))?;
    Ok(format!("The approval of {host} and its runners ended.\n"))
}
