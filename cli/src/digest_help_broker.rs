//! Broker calls of `coor digest --help-wanted`: the lease calls of `--take` and the start confirmation `--started <PR>` of NeoTech/agent-swarm#589 (docs/protocol.md, section 7, **Start limit**); the feature check of NeoTech/agent-swarm#276.

use std::time::Duration;

use serde_json::{json, Value};

use crate::credentials;
use crate::digest::DigestArgs;
use crate::digest_help_render::to_stderr;
use crate::endpoint::Endpoint;
use crate::error::CoorError;
use crate::features::{self, Support};
use crate::http::{self, Client};
use crate::lease_key::LeaseKey;
use crate::settings;

/// The broker feature of the start limit.
pub(crate) const TAKE_START: &str = "take-start";
/// A take of `--take` ends after this time unless `--started` confirms it (#589).
pub(crate) const START_WITHIN_S: u64 = 600;

/// Retry budget for broker lease calls, matching `coor next` / `coor lease`.
const ATTEMPTS: u32 = 3;
const RETRY_WAIT: Duration = Duration::from_millis(500);

pub(crate) fn with_retries<T>(call: impl Fn() -> Result<T, CoorError>) -> Result<T, CoorError> {
    let mut wait = RETRY_WAIT;
    let mut attempt = 1;
    loop {
        match call() {
            Err(err) if err.is_transient() && attempt < ATTEMPTS => {
                std::thread::sleep(wait);
                wait *= 2;
                attempt += 1;
            }
            result => return result,
        }
    }
}

/// The broker calls of `--take`, so a test can drive the lease loop.
pub(crate) trait LeaseBroker {
    fn leases(&self) -> Result<Value, CoorError>;
    fn take(&self, payload: &Value) -> Result<Value, CoorError>;
    /// Release the lease of `key` only while its id is `lease_id` (#566).
    fn release(&self, key: &str, lease_id: &str) -> Result<Value, CoorError>;
}

impl LeaseBroker for Client {
    fn leases(&self) -> Result<Value, CoorError> {
        with_retries(|| self.get_json("leases"))
    }
    fn take(&self, payload: &Value) -> Result<Value, CoorError> {
        with_retries(|| self.post_json("leases", payload))
    }
    fn release(&self, key: &str, lease_id: &str) -> Result<Value, CoorError> {
        let key = LeaseKey::parse(key).map_err(CoorError::Protocol)?;
        with_retries(|| crate::lease_release::delete(self, &key, lease_id, None))
    }
}

/// The start limit of a take: `START_WITHIN_S` on a broker that lists
/// `take-start`, else None. A broker without the feature refuses the field,
/// so an older broker keeps the take of today. A failed health read gives
/// None with a note: the take keeps the behaviour of today.
pub(crate) fn start_within(endpoint: &Endpoint) -> Option<u64> {
    match http::compatible_health(endpoint)
        .and_then(|health| features::support(&health, TAKE_START))
    {
        Ok(support) => start_for(support),
        Err(err) => {
            to_stderr(&format!(
                "the take has no start limit: the broker health read failed: {err}"
            ));
            None
        }
    }
}

/// The start limit for one feature answer.
pub(crate) fn start_for(support: Support) -> Option<u64> {
    (support == Support::Listed).then_some(START_WITHIN_S)
}

/// Run `coor digest --help-wanted --started <PR>`.
pub(crate) fn run_started(
    parsed: &DigestArgs,
    pr: u64,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<String, CoorError> {
    let settings = settings::load(&parsed.overrides, env)?;
    // The lease of a different repository is not the take to confirm.
    crate::digest_help::take_repo(parsed, settings.channel.as_str())?;
    require_listed(&http::compatible_health(&settings.endpoint)?)?;
    let token = credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint)?;
    let client = Client::new(&settings.endpoint, &settings.channel, &token);
    confirm_start(&client, pr)
}

/// `--started` needs a broker that lists `take-start`. A broker from before
/// the feature list does not know the field `started` either: it would answer
/// 400, so it gets the exit 3 of a missing feature, not a failed call.
pub(crate) fn require_listed(health: &Value) -> Result<(), CoorError> {
    if features::support(health, TAKE_START)? == Support::Listed {
        return Ok(());
    }
    let version = health
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    Err(CoorError::Unsupported(format!(
        "broker v{version} has no '{TAKE_START}': skipped"
    )))
}

/// Confirm the start of the own take of PR `pr`. A take that ended, or one
/// of a different agent, is exit 4: the caller must not start. A success is
/// only the lease object of the PR with no `start_limit` (docs/protocol.md,
/// section 7, **Start limit**): an answer that still has the limit means the
/// lease can still end, so it is an error and not a start.
pub(crate) fn confirm_start(broker: &dyn LeaseBroker, pr: u64) -> Result<String, CoorError> {
    let key = format!("file:pr/{pr}");
    let payload = json!({"key": key, "kind": "file", "pr": pr, "started": true});
    match broker.take(&payload) {
        Ok(answer) => {
            crate::digest_help::check_pr_lease(&answer, &key)?;
            // An empty id or a bad expiry is not a lease that the broker holds.
            let text = |field: &str| answer.get(field).and_then(Value::as_str).unwrap_or("");
            if text("lease_id").is_empty() || crate::pick_issue::parse_time(text("expires_at")).is_none() {
                return Err(CoorError::Protocol(format!(
                    "the answer for PR {pr} has no lease id or no valid expiry: the start is not confirmed; do not start"
                )));
            }
            if answer.get("start_limit").is_some_and(|limit| !limit.is_null()) {
                return Err(CoorError::Protocol(format!(
                    "the broker kept the start limit of PR {pr}: the start is not confirmed; do not start"
                )));
            }
            Ok(format!("{answer}\n"))
        }
        Err(CoorError::Refused { status: 404, .. }) => Err(CoorError::NotHolder(format!(
            "the take of PR {pr} ended before the start was confirmed: do not start; take a PR again"
        ))),
        Err(CoorError::Refused { status: 409, code, message }) if code == "lease_held" => Err(
            CoorError::NotHolder(format!("a different agent holds PR {pr}: do not start ({message})")),
        ),
        Err(err) => Err(err),
    }
}
