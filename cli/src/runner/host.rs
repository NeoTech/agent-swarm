//! The commands of a runner host: `coor runner enrol` (the key and the pin of the creating agent) and `coor runner add` (one runner for one job); docs/decisions/304-runner-enrolment.md, sections 13.2 and 13.12; NeoTech/agent-swarm#304.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::broker::{Asked, Broker};
use super::receive::{HostSide, Opened};
use super::serve::say;
use super::store::Creator;
use super::{catch_signals, launch, stop_requested, Context};
use crate::error::CoorError;

/// The time between two looks at the broker while a runner runs.
const WATCH: Duration = Duration::from_secs(5);
/// The default time for the pick-up (worker/src/runner_rules.ts).
const DEFAULT_TTL_S: u32 = 900;

pub(super) fn enrol(context: &Context) -> Result<String, CoorError> {
    let creator = Creator {
        agent: context.args.needed("creator")?.into(),
        fingerprint: context.fingerprint("creator-fingerprint")?,
    };
    if !crate::message::is_agent_id(&creator.agent) {
        return Err(CoorError::Usage("--creator needs an agent id".into()));
    }
    let key = context.store.key_or_new()?;
    let host: Value = context
        .agent()?
        .call(json!({"op": "enrol", "public_key": key.public()}))?;
    context
        .store
        .change_pins(|pins| pins.creator = Some(creator))?;
    let name = context.agent_id()?;
    Ok(format!(
        "State: {}\nFingerprint: {}\nGive this fingerprint to the admin and to the operator of the creating agent by\nphone, in person or over another way than this channel. Then they run:\n  coor runner approve {name} --fingerprint <fingerprint> --labels <labels>\n  coor runner pin {name} --fingerprint <fingerprint>\n",
        crate::error::one_line(host["state"].as_str().unwrap_or("unknown")),
        key.fingerprint(),
    ))
}

pub(super) fn add(context: &Context, diag: &mut dyn Write) -> Result<String, CoorError> {
    if cfg!(not(unix)) {
        return Err(launch::no_host());
    }
    let args = &context.args;
    let labels = args.list("labels")?.unwrap_or_default();
    if labels.is_empty() {
        return Err(CoorError::Usage(
            "coor runner add needs --labels; --interactive asks for it on a terminal".into(),
        ));
    }
    let template = PathBuf::from(args.needed("runner-dir")?);
    let ttl = args
        .number("ttl")?
        .map(|ttl| u32::try_from(ttl).unwrap_or(u32::MAX));
    launch::check_template(&template)?;
    let key = context.store.key()?;
    let (Some(key), Some(creator)) = (key, context.store.pins()?.creator) else {
        return Err(CoorError::Config(
            "this host is not enrolled: run coor runner enrol first".into(),
        ));
    };
    let client = context.agent()?;
    let host = HostSide {
        broker: &client,
        channel: &context.settings.channel,
        agent: context.agent_id()?,
        key: &key,
        creator: &creator,
        pause: &|| std::thread::sleep(Duration::from_secs(1)),
        stop: &stop_requested,
    };
    catch_signals();
    let after = host.newest()?;
    let asked = host.ask(&labels, ttl)?;
    say(diag, &format!("waiting for the runner {}", asked.name));
    let limit = Duration::from_secs(u64::from(ttl.unwrap_or(DEFAULT_TTL_S)) + 60);
    let ended = host
        .receive(&asked, &labels, after, limit)
        .and_then(|opened| start(context, &host, &asked, &template, &opened, diag));
    let good = matches!(ended, Ok(Some(0)));
    // The row can have ended before, for example by a remove: that is not an error.
    if let Err(err) = host.finish(&asked.id, good) {
        say(
            diag,
            &format!("the broker does not know that the runner ended: {err}"),
        );
    }
    match ended? {
        Some(0) => Ok(format!("{} ended.\n", asked.name)),
        Some(code) => Err(CoorError::Io(format!(
            "the runner {} ended with the exit code {code}",
            asked.name
        ))),
        None => Err(CoorError::Io(format!(
            "the runner {} was stopped",
            asked.name
        ))),
    }
}

/// Run the runner in its own directory. The directory goes when this function ends.
fn start(
    context: &Context,
    host: &HostSide,
    asked: &Asked,
    template: &Path,
    opened: &Opened,
    diag: &mut dyn Write,
) -> Result<Option<i32>, CoorError> {
    let dir = launch::RunDir::make(&context.store.runs(), &asked.name, template, diag)?;
    let hook = launch::write_hook(&dir, &context.settings.channel, &opened.label_events)?;
    let mut command = launch::command(&dir, &hook, &opened.config, context.env);
    say(diag, &format!("the runner {} starts", asked.name));
    let mut next = Instant::now() + WATCH;
    launch::run(&mut command, &mut || {
        if stop_requested() {
            return true;
        }
        if Instant::now() < next {
            return false;
        }
        next = Instant::now() + WATCH;
        // Removed, revoked or lost; or the token of this host ended. A broker that is away does not stop a job.
        match host.status(&asked.id) {
            Ok(row) => row.state == "ended" && row.outcome.as_deref() != Some("finished"),
            Err(CoorError::Refused { status, .. }) => matches!(status, 401 | 403),
            Err(_) => false,
        }
    })
}
