//! The options of `coor agent service` (NeoTech/agent-swarm#331); the word walker of args.rs.

use crate::args::{no_value, unknown, Word, Words};
use crate::error::CoorError;

pub const SERVICE_USAGE: &str = "\
Usage: coor agent service install|check|remove (<name> | --all) [options]

Keep `coor agent run <name>` running as a service of the user: a systemd user
unit on Linux (~/.config/systemd/user/coor-agent-<name>.service), a launchd
agent on macOS (~/Library/LaunchAgents/coor.agent.<name>.plist) or the task
coor-agent-<name> of the Task Scheduler on Windows (no administrator rights;
its text is in ~/AppData/Local/coor/services). The unit starts at login (and
at boot with systemd linger) and restarts the loop after a failure. It holds
no token: the loop reads the credentials of the agent folder. stdout and
stderr of the loop go to <agent folder>/service.log.

  install   Write the unit, then enable and start it. A second install with
            the same text changes nothing. A changed text restarts a running
            service (the running session ends).
  check     Change nothing. Report each difference to install (a missing or
            edited unit, a service that does not run). Exit 1 on a difference.
  remove    Stop the service (the running session ends), disable it and
            delete the unit. The agent folder stays.

  --all               Each agent folder with an agent.env (remove: also each
                      installed coor agent unit).
  --dry-run           install: print the unit and change nothing.
  --agents-dir <dir>  The folder of the agent folders (default: ~/agents).
  --interactive       Ask on the terminal for each value that no flag gives,
                      show a summary and ask to confirm before a write.
                      Without it, coor asks nothing.

`status` is a name for check and `uninstall` a name for remove.
A pause without a stop: touch <agent folder>/STOP.
On Windows the task starts the loop each minute while it does not run, also
after exit 0 and exit 2, and only while you are logged in.
";

/// The action of `coor agent service`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Action {
    #[default]
    Install,
    Check,
    Remove,
}

/// The parsed options of `coor agent service`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ServiceArgs {
    pub help: bool,
    pub action: Action,
    pub action_given: bool,
    /// One agent, or None with `all`.
    pub name: Option<String>,
    pub all: bool,
    pub dry_run: bool,
    pub agents_dir: Option<String>,
    pub interactive: bool,
}

pub fn parse_service(words: &[String]) -> Result<ServiceArgs, CoorError> {
    let mut args = ServiceArgs::default();
    let mut action = None;
    let mut words = Words::new(words);
    while let Some(word) = words.next() {
        let (name, inline) = match word {
            Word::Plain(value) if action.is_none() => {
                action = Some(match value.as_str() {
                    "install" => Action::Install,
                    "check" | "status" => Action::Check,
                    "remove" | "uninstall" => Action::Remove,
                    other => {
                        return Err(CoorError::Usage(format!(
                            "unknown service action '{other}'; use install, check or remove"
                        )))
                    }
                });
                continue;
            }
            Word::Plain(value) if args.name.is_none() => {
                args.name = Some(value);
                continue;
            }
            Word::Plain(_) => {
                return Err(CoorError::Usage(
                    "coor agent service takes one agent name (or --all)".into(),
                ))
            }
            Word::Option(name, inline) => (name, inline),
        };
        match name.as_str() {
            "help" => {
                no_value(&name, &inline)?;
                args.help = true;
            }
            "all" => {
                no_value(&name, &inline)?;
                args.all = true;
            }
            "dry-run" => {
                no_value(&name, &inline)?;
                args.dry_run = true;
            }
            "interactive" => {
                no_value(&name, &inline)?;
                args.interactive = true;
            }
            "agents-dir" => args.agents_dir = Some(words.value(&name, inline)?),
            _ => return Err(unknown("agent service", &name)),
        }
    }
    if args.help {
        return Ok(args);
    }
    args.action_given = action.is_some();
    args.action = match (action, args.interactive) {
        (Some(a), _) => a,
        (None, true) => Action::Install,
        (None, false) => {
            return Err(CoorError::Usage(
                "give an action: coor agent service install|check|remove <name>; --interactive asks for it on a terminal".into(),
            ))
        }
    };
    match (&args.name, args.all) {
        (Some(_), true) => {
            return Err(CoorError::Usage(
                "give an agent name or --all, not both".into(),
            ))
        }
        (None, false) if !args.interactive => {
            return Err(CoorError::Usage(
                "give an agent name or --all; --interactive asks for it on a terminal".into(),
            ))
        }
        (Some(name), false) => super::layout::check_name(name)?,
        (None, _) => {}
    }
    if args.dry_run && args.action != Action::Install {
        return Err(CoorError::Usage(
            "--dry-run is an option of install; check changes nothing already".into(),
        ));
    }
    Ok(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_options_are_parsed_and_bad_ones_refused() {
        let args =
            parse_service(&words(&["install", "bot", "--agents-dir=/a", "--dry-run"])).unwrap();
        assert_eq!(args.action, Action::Install);
        assert_eq!(args.name.as_deref(), Some("bot"));
        assert_eq!(args.agents_dir.as_deref(), Some("/a"));
        assert!(args.dry_run);
        assert_eq!(
            parse_service(&words(&["status", "--all"])).unwrap().action,
            Action::Check
        );
        assert_eq!(
            parse_service(&words(&["uninstall", "bot"])).unwrap().action,
            Action::Remove
        );
        assert!(parse_service(&words(&["--help"])).unwrap().help);
        for bad in [
            &[][..],
            &["install"],
            &["start", "bot"],
            &["install", "bot", "--all"],
            &["install", "bot", "two"],
            &["check", "bot", "--dry-run"],
            &["remove", "Bad/Name"],
            &["install", "bot", "--loud"],
            &["install", "--all=yes"],
        ] {
            assert!(parse_service(&words(bad)).is_err(), "{bad:?}");
        }
        assert!(parse_service(&words(&["install"]))
            .unwrap_err()
            .to_string()
            .contains("--interactive"));
        let interactive = parse_service(&words(&["install", "--interactive"])).unwrap();
        assert!(interactive.interactive && interactive.action_given && interactive.name.is_none());
        let no_action = parse_service(&words(&["--interactive"])).unwrap();
        assert!(no_action.interactive && !no_action.action_given);
    }
}
