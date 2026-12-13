//! Admin login options for issue #77; command form from docs/admin-guide.md.

use super::args::{is_worker_name, DEFAULT_WORKER_NAME};
use crate::args::{no_value, Word, Words};
use crate::channel::Channel;
use crate::error::CoorError;
use crate::settings::Overrides;

pub const USAGE: &str = "\
Usage: coor admin login setup [--name <worker>] [--account <name>] [--rotate-secret] [--home <folder>] [--interactive]
       coor admin login on|off|status [<owner/repo>] [--home <admin-folder>] [--worker-url <url>] [--interactive]

Setup reads the Client ID and client secret at hidden terminal prompts.
--rotate-secret reads and replaces only the client secret.
--interactive asks for any omitted setup options and confirms before writing.
The default Worker name is coor-broker.
";

pub struct Options {
    pub action: String,
    pub worker: String,
    pub worker_given: bool,
    pub account: Option<String>,
    pub rotate: bool,
    pub rotate_given: bool,
    pub interactive: bool,
    pub settings: Overrides,
}

pub fn parse(words: &[String]) -> Result<Option<Options>, CoorError> {
    let refused =
        || CoorError::Usage("invalid login admin command; run 'coor admin login --help'".into());
    let rest = words.strip_prefix(&["login".into()]).ok_or_else(refused)?;
    if rest.is_empty() || matches!(rest, [arg] if arg == "--help" || arg == "-h") {
        return Ok(None);
    }
    let (action, rest) = match rest.split_first() {
        Some((first, tail)) if matches!(first.as_str(), "setup" | "on" | "off" | "status") => {
            (first.clone(), tail)
        }
        Some((first, _)) if first.starts_with('-') => (String::new(), rest),
        _ => return Err(refused()),
    };
    let mut options = Options {
        action: action.clone(),
        worker: DEFAULT_WORKER_NAME.into(),
        worker_given: false,
        account: None,
        rotate: false,
        rotate_given: false,
        interactive: false,
        settings: Overrides::default(),
    };
    let setup = action == "setup";
    let any_action = action.is_empty();
    let mut args = Words::new(rest);
    let mut seen = std::collections::HashSet::new();
    while let Some(word) = args.next() {
        match word {
            Word::Plain(value) if !setup && !any_action && options.settings.channel.is_none() => {
                Channel::parse(&value).map_err(|_| refused())?;
                options.settings.channel = Some(value);
            }
            Word::Option(name, inline) if seen.insert(name.clone()) => match name.as_str() {
                "help" => {
                    no_value(&name, &inline)?;
                    return Ok(None);
                }
                "home" => options.settings.home = Some(args.value(&name, inline)?),
                "interactive" => {
                    no_value(&name, &inline)?;
                    options.interactive = true;
                }
                "worker-url" if !setup && !any_action => {
                    options.settings.worker_url = Some(args.value(&name, inline)?)
                }
                "name" if setup || any_action => {
                    options.worker = args.value(&name, inline)?;
                    options.worker_given = true;
                }
                "account" if setup || any_action => {
                    options.account = Some(args.value(&name, inline)?)
                }
                "rotate-secret" if setup || any_action => {
                    no_value(&name, &inline)?;
                    options.rotate = true;
                    options.rotate_given = true;
                }
                _ => return Err(refused()),
            },
            _ => return Err(refused()),
        }
    }
    if any_action && !options.interactive {
        return Err(refused());
    }
    if !is_worker_name(&options.worker) {
        return Err(refused());
    }
    if !any_action && !setup && options.settings.channel.is_none() && !options.interactive {
        return Err(CoorError::Usage(
            "invalid login admin command; run 'coor admin login --help' or pass --interactive"
                .into(),
        ));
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
    fn interactive_accepts_omitted_action_or_channel() {
        let any = parse(&words(&["login", "--interactive"])).unwrap().unwrap();
        assert!(any.interactive && any.action.is_empty());
        let on = parse(&words(&["login", "on", "--interactive"]))
            .unwrap()
            .unwrap();
        assert!(on.interactive && on.action == "on" && on.settings.channel.is_none());
        assert!(parse(&words(&["login", "on"]))
            .err()
            .unwrap()
            .to_string()
            .contains("--interactive"));
    }
}
