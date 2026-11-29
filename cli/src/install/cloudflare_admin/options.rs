//! Command options and teardown confirmation for coor admin cloudflare, from NeoTech/agent-swarm#40.

use super::super::args::{is_worker_name, DEFAULT_WORKER_NAME};
use crate::args::{no_value, Word, Words};
use crate::error::CoorError;

pub const USAGE: &str = "\
Usage: coor admin cloudflare init [--account <name>] [--revoke-bootstrap]
       coor admin cloudflare rotate [--account <name>]
       coor admin cloudflare teardown --confirm <worker-name> [--name <worker>] [--account <name>]
       coor admin cloudflare status [--name <worker>] [--account <name>]

Each command accepts --dry-run and --home <folder>.
The default Worker name is coor-broker. Use --name for a different Worker.
";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Init,
    Rotate,
    Teardown,
    Status,
}

pub struct Options {
    pub action: Action,
    pub account: Option<String>,
    pub home: Option<String>,
    pub worker: String,
    pub dry: bool,
    pub revoke_bootstrap: bool,
}

pub fn parse(words: &[String]) -> Result<Option<Options>, CoorError> {
    let refused = || CoorError::Usage("invalid admin command; run 'coor admin --help'".into());
    let help = |word: &str| matches!(word, "--help" | "-h");
    let Some((group, rest)) = words.split_first() else {
        return Ok(None);
    };
    if help(group) && rest.is_empty() {
        return Ok(None);
    }
    if group != "cloudflare" {
        return Err(refused());
    }
    let Some((action, rest)) = rest.split_first() else {
        return Ok(None);
    };
    let action = match action.as_str() {
        "init" => Action::Init,
        "rotate" => Action::Rotate,
        "teardown" => Action::Teardown,
        "status" => Action::Status,
        word if help(word) && rest.is_empty() => return Ok(None),
        _ => return Err(refused()),
    };
    let mut options = Options {
        action,
        account: None,
        home: None,
        worker: DEFAULT_WORKER_NAME.into(),
        dry: false,
        revoke_bootstrap: false,
    };
    let mut confirmation = None;
    let mut words = Words::new(rest);
    let mut seen = std::collections::HashSet::new();
    while let Some(word) = words.next() {
        let Word::Option(name, inline) = word else {
            return Err(refused());
        };
        if !seen.insert(name.clone()) {
            return Err(refused());
        }
        match name.as_str() {
            "help" => {
                no_value(&name, &inline)?;
                return Ok(None);
            }
            "account" => options.account = Some(words.value(&name, inline)?),
            "home" => options.home = Some(words.value(&name, inline)?),
            "name" if matches!(action, Action::Teardown | Action::Status) => {
                options.worker = words.value(&name, inline)?;
            }
            "confirm" if action == Action::Teardown => {
                confirmation = Some(words.value(&name, inline)?)
            }
            "dry-run" => {
                no_value(&name, &inline)?;
                options.dry = true;
            }
            "revoke-bootstrap" if action == Action::Init => {
                no_value(&name, &inline)?;
                options.revoke_bootstrap = true;
            }
            _ => return Err(refused()),
        }
    }
    if !is_worker_name(&options.worker) {
        return Err(CoorError::Usage("invalid Worker name".into()));
    }
    if action == Action::Teardown && confirmation.as_deref() != Some(&options.worker) {
        return Err(CoorError::Usage(
            "teardown requires --confirm with the exact Worker name".into(),
        ));
    }
    Ok(Some(options))
}
