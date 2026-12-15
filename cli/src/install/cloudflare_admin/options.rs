//! Command options and teardown confirmation for coor admin cloudflare, from NeoTech/agent-swarm#40.

use super::super::args::{is_worker_name, DEFAULT_WORKER_NAME};
use crate::args::{no_value, Word, Words};
use crate::error::CoorError;

pub const USAGE: &str = "\
Usage: coor admin cloudflare init [--account <name>] [--revoke-bootstrap]
       coor admin cloudflare rotate [--account <name>]
       coor admin cloudflare teardown --confirm <worker-name> [--name <worker>] [--account <name>]
       coor admin cloudflare status [--name <worker>] [--account <name>]

Each command accepts --dry-run, --home <folder> and --interactive.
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
    pub action_given: bool,
    pub account: Option<String>,
    pub home: Option<String>,
    pub worker: String,
    pub name_given: bool,
    pub dry: bool,
    pub revoke_bootstrap: bool,
    pub revoke_given: bool,
    pub interactive: bool,
    /// The `--confirm` text. The guided flow checks it again after it asks for the Worker name.
    pub confirmation: Option<String>,
    pub confirmed: bool,
}

impl Options {
    /// The actions that accept every flag given. A guided run with no action offers only these.
    pub fn allowed_actions(&self) -> Vec<Action> {
        [
            Action::Init,
            Action::Rotate,
            Action::Teardown,
            Action::Status,
        ]
        .into_iter()
        .filter(|action| {
            (!self.name_given || matches!(action, Action::Teardown | Action::Status))
                && (self.confirmation.is_none() || *action == Action::Teardown)
                && (!self.revoke_given || *action == Action::Init)
        })
        .collect()
    }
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
    let (action, action_given, rest) = match rest.split_first() {
        None => return Ok(None),
        Some((first, tail)) => match first.as_str() {
            "init" => (Action::Init, true, tail),
            "rotate" => (Action::Rotate, true, tail),
            "teardown" => (Action::Teardown, true, tail),
            "status" => (Action::Status, true, tail),
            word if help(word) && tail.is_empty() => return Ok(None),
            word if word.starts_with('-') => (Action::Init, false, rest),
            _ => return Err(refused()),
        },
    };
    let mut options = Options {
        action,
        action_given,
        account: None,
        home: None,
        worker: DEFAULT_WORKER_NAME.into(),
        name_given: false,
        dry: false,
        revoke_bootstrap: false,
        revoke_given: false,
        interactive: false,
        confirmation: None,
        confirmed: false,
    };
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
            "name" if !action_given || matches!(action, Action::Teardown | Action::Status) => {
                options.worker = words.value(&name, inline)?;
                options.name_given = true;
            }
            "confirm" if !action_given || action == Action::Teardown => {
                options.confirmation = Some(words.value(&name, inline)?)
            }
            "dry-run" => {
                no_value(&name, &inline)?;
                options.dry = true;
            }
            "interactive" => {
                no_value(&name, &inline)?;
                options.interactive = true;
            }
            "revoke-bootstrap" if !action_given || action == Action::Init => {
                no_value(&name, &inline)?;
                options.revoke_bootstrap = true;
                options.revoke_given = true;
            }
            _ => return Err(refused()),
        }
    }
    if !action_given && (!options.interactive || options.allowed_actions().is_empty()) {
        return Err(refused());
    }
    if !is_worker_name(&options.worker) {
        return Err(CoorError::Usage("invalid Worker name".into()));
    }
    if action_given && action == Action::Teardown {
        options.confirmed = options.confirmation.as_deref() == Some(options.worker.as_str());
        if !options.confirmed && !options.interactive {
            return Err(CoorError::Usage(
                "teardown requires --confirm with the exact Worker name; --interactive asks for it on a terminal".into(),
            ));
        }
    }
    Ok(Some(options))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn interactive_accepts_missing_action_or_missing_teardown_confirm() {
        let pick = parse(&words(&["cloudflare", "--interactive"]))
            .unwrap()
            .unwrap();
        assert!(pick.interactive && !pick.action_given);
        let teardown = parse(&words(&["cloudflare", "teardown", "--interactive"]))
            .unwrap()
            .unwrap();
        assert!(teardown.interactive && !teardown.confirmed);
        assert!(parse(&words(&["cloudflare", "teardown"]))
            .err()
            .unwrap()
            .to_string()
            .contains("--interactive"));
        assert!(parse(&words(&["cloudflare", "--name", "w"])).is_err());
    }

    #[test]
    fn guided_run_without_action_keeps_flags_and_offers_only_matching_actions() {
        let named = parse(&words(&["cloudflare", "--name", "w", "--interactive"]))
            .unwrap()
            .unwrap();
        assert!(named.allowed_actions() == [Action::Teardown, Action::Status]);
        let confirm = parse(&words(&["cloudflare", "--confirm", "w", "--interactive"]))
            .unwrap()
            .unwrap();
        assert!(confirm.allowed_actions() == [Action::Teardown]);
        assert_eq!(confirm.confirmation.as_deref(), Some("w"));
        assert!(
            !confirm.confirmed,
            "confirmed only after the action is known"
        );
        let revoke = parse(&words(&[
            "cloudflare",
            "--revoke-bootstrap",
            "--interactive",
        ]))
        .unwrap()
        .unwrap();
        assert!(revoke.allowed_actions() == [Action::Init]);
        assert!(parse(&words(&[
            "cloudflare",
            "--revoke-bootstrap",
            "--name",
            "w",
            "--interactive"
        ]))
        .is_err());
    }
}
