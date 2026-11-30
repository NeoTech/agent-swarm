//! Admin login options for issue #77; command form from docs/admin-guide.md.

use super::args::{is_worker_name, DEFAULT_WORKER_NAME};
use crate::args::{no_value, Word, Words};
use crate::channel::Channel;
use crate::error::CoorError;
use crate::settings::Overrides;

pub const USAGE: &str = "\
Usage: coor admin login setup [--name <worker>] [--account <name>] [--rotate-secret] [--home <folder>]
       coor admin login on|off|status <owner/repo> [--home <admin-folder>] [--worker-url <url>]

Setup reads the Client ID and client secret at hidden terminal prompts.
--rotate-secret reads and replaces only the client secret.
The default Worker name is coor-broker.
";

pub struct Options {
    pub action: String,
    pub worker: String,
    pub account: Option<String>,
    pub rotate: bool,
    pub settings: Overrides,
}

pub fn parse(words: &[String]) -> Result<Option<Options>, CoorError> {
    let refused =
        || CoorError::Usage("invalid login admin command; run 'coor admin login --help'".into());
    let rest = words.strip_prefix(&["login".into()]).ok_or_else(refused)?;
    if rest.is_empty() || matches!(rest, [arg] if arg == "--help" || arg == "-h") {
        return Ok(None);
    }
    let (action, rest) = rest.split_first().ok_or_else(refused)?;
    if !matches!(action.as_str(), "setup" | "on" | "off" | "status") {
        return Err(refused());
    }
    let mut options = Options {
        action: action.clone(),
        worker: DEFAULT_WORKER_NAME.into(),
        account: None,
        rotate: false,
        settings: Overrides::default(),
    };
    let setup = action == "setup";
    let mut args = Words::new(rest);
    let mut seen = std::collections::HashSet::new();
    while let Some(word) = args.next() {
        match word {
            Word::Plain(value) if !setup && options.settings.channel.is_none() => {
                Channel::parse(&value).map_err(|_| refused())?;
                options.settings.channel = Some(value);
            }
            Word::Option(name, inline) if seen.insert(name.clone()) => match name.as_str() {
                "help" => {
                    no_value(&name, &inline)?;
                    return Ok(None);
                }
                "home" => options.settings.home = Some(args.value(&name, inline)?),
                "worker-url" if !setup => {
                    options.settings.worker_url = Some(args.value(&name, inline)?)
                }
                "name" if setup => options.worker = args.value(&name, inline)?,
                "account" if setup => options.account = Some(args.value(&name, inline)?),
                "rotate-secret" if setup => {
                    no_value(&name, &inline)?;
                    options.rotate = true;
                }
                _ => return Err(refused()),
            },
            _ => return Err(refused()),
        }
    }
    if !is_worker_name(&options.worker) || (!setup && options.settings.channel.is_none()) {
        return Err(refused());
    }
    Ok(Some(options))
}
