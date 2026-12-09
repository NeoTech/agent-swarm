//! Options of `coor monitor` and `coor send`, and the word reader that `coor lease` and `coor token` share; command forms from NeoTech/agent-swarm#11 (Research 3/7).

use crate::channel::Channel;
use crate::error::CoorError;
use crate::message::MAX_SEQ;
use crate::settings::Overrides;

/// The usage text of `coor monitor`.
pub const MONITOR_USAGE: &str = "\
Usage: coor monitor [--once] [--all] [--from <seq>] [--jq <expression>] [settings]

Print one line of JSON for each message, with its channel. Repeat --channel
to monitor multiple channels. Each channel keeps its own position.

  --once          exit after the first new message
  --all           print each message, also the ones for other agents
  --from <seq>    continue after this sequence number in each channel (0 = the whole log)
";

/// The usage text of `coor send`.
pub const SEND_USAGE: &str = "\
Usage: coor send [--to <address>] [--nonce <key>] [--notify] [settings] [--] <message>

Post one message. Exit code 0 means that the broker stored it.

  --to <address>  all (default), group:<name> or an agent id
  --nonce <key>   the retry key: 8 to 64 characters of A-Z a-z 0-9 _ -
                  (default: a new random key)
  --notify        ring the console bell of each person that the message is
                  for (to all or to web-console-<user>). Needs the role
                  worker or higher

--flush retries pending sends from the local outbox. Exit code 6 means the
broker is unreachable. Pending sends keep their retry key. The stderr line shows
the retry key. Run the same command again with '--nonce <key>': the broker
stores the message one time.
";

/// The settings options that the two commands share.
pub const SETTINGS_USAGE: &str = "\
Settings (flag, then environment, then ~/.coor/config.toml):
  --worker-url <url>     COOR_WORKER_URL   worker_url
  --channel <owner/repo> COOR_CHANNEL      channel
  --agent-id <id>        COOR_AGENT_ID     agent_id
  --home <folder>        COOR_HOME         the settings folder (default ~/.coor)
The token is read only from the file 'credentials' in the settings folder
(mode 0600 on Unix, private ACL on Windows). It has the line: token = \"...\"
";

/// The parsed options of `coor monitor`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MonitorArgs {
    pub overrides: Overrides,
    pub channels: Vec<String>,
    pub once: bool,
    pub all: bool,
    pub from: Option<u64>,
    /// `--jq` (#393): the filter of each printed message.
    pub jq: Option<String>,
    pub help: bool,
}

/// The parsed options of `coor send`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SendArgs {
    pub overrides: Overrides,
    pub to: Option<String>,
    pub nonce: Option<String>,
    /// `--notify`: the console bell counts the message (NeoTech/agent-swarm#228).
    pub notify: bool,
    pub message: String,
    pub flush: bool,
    pub help: bool,
}

/// One word of the command line.
pub(crate) enum Word {
    /// `--name` or `--name=value`.
    Option(String, Option<String>),
    /// A word that is not an option.
    Plain(String),
}

/// Walks the words. After `--` each word is plain.
pub(crate) struct Words<'a> {
    items: std::iter::Cloned<std::slice::Iter<'a, String>>,
    plain_only: bool,
}

impl<'a> Words<'a> {
    pub(crate) fn new(args: &'a [String]) -> Words<'a> {
        Words {
            items: args.iter().cloned(),
            plain_only: false,
        }
    }

    pub(crate) fn next(&mut self) -> Option<Word> {
        loop {
            let item = self.items.next()?;
            if self.plain_only {
                return Some(Word::Plain(item));
            }
            if item == "--" {
                self.plain_only = true;
                continue;
            }
            if item == "-h" {
                return Some(Word::Option("help".into(), None));
            }
            return Some(match item.strip_prefix("--") {
                Some(rest) => match rest.split_once('=') {
                    Some((name, value)) => Word::Option(name.into(), Some(value.into())),
                    None => Word::Option(rest.into(), None),
                },
                None => Word::Plain(item),
            });
        }
    }

    /// The value of an option: after `=`, or the next word.
    pub(crate) fn value(
        &mut self,
        name: &str,
        inline: Option<String>,
    ) -> Result<String, CoorError> {
        inline
            .or_else(|| self.items.next())
            .ok_or_else(|| CoorError::Usage(format!("the option --{name} needs a value")))
    }
}

pub(crate) fn no_value(name: &str, inline: &Option<String>) -> Result<(), CoorError> {
    match inline {
        None => Ok(()),
        Some(_) => Err(CoorError::Usage(format!(
            "the option --{name} takes no value"
        ))),
    }
}

/// Handle a settings option. `Ok(false)` means: the option is not one.
pub(crate) fn settings_option(
    overrides: &mut Overrides,
    words: &mut Words<'_>,
    name: &str,
    inline: Option<String>,
) -> Result<bool, CoorError> {
    let slot = match name {
        "worker-url" => &mut overrides.worker_url,
        "channel" => &mut overrides.channel,
        "agent-id" => &mut overrides.agent_id,
        "home" => &mut overrides.home,
        _ => return Ok(false),
    };
    if name == "channel" && slot.is_some() {
        return Err(CoorError::Usage("this command takes one --channel".into()));
    }
    let value = words.value(name, inline)?;
    if name == "channel" {
        Channel::option(name, &value)?;
    }
    *slot = Some(value);
    Ok(true)
}

pub(crate) fn unknown(command: &str, name: &str) -> CoorError {
    CoorError::Usage(format!(
        "unknown option --{name}; run 'coor {command} --help'"
    ))
}

/// Parse the words after `coor monitor`.
pub fn parse_monitor(args: &[String]) -> Result<MonitorArgs, CoorError> {
    let mut parsed = MonitorArgs::default();
    let mut words = Words::new(args);
    while let Some(word) = words.next() {
        let (name, inline) = match word {
            Word::Option(name, inline) => (name, inline),
            Word::Plain(text) => {
                return Err(CoorError::Usage(format!(
                    "coor monitor takes no argument '{}'; run 'coor monitor --help'",
                    text.chars().take(40).collect::<String>()
                )))
            }
        };
        match name.as_str() {
            "help" => parsed.help = true,
            "channel" => {
                let value = words.value(&name, inline)?;
                Channel::option(&name, &value)?;
                parsed.channels.push(value);
            }
            "once" => {
                no_value(&name, &inline)?;
                parsed.once = true;
            }
            "jq" => crate::jq::option(&mut parsed.jq, &mut words, inline)?,
            "all" => {
                no_value(&name, &inline)?;
                parsed.all = true;
            }
            "from" => {
                let text = words.value(&name, inline)?;
                let seq = text.parse::<u64>().ok().filter(|seq| *seq <= MAX_SEQ);
                parsed.from = Some(seq.ok_or_else(|| {
                    CoorError::Usage("the option --from needs a whole number from 0".into())
                })?);
            }
            _ => {
                if !settings_option(&mut parsed.overrides, &mut words, &name, inline)? {
                    return Err(unknown("monitor", &name));
                }
            }
        }
    }
    Ok(parsed)
}

/// Parse the words after `coor send`. The plain words are the message, with
/// one space between them.
pub fn parse_send(args: &[String]) -> Result<SendArgs, CoorError> {
    let mut parsed = SendArgs::default();
    let mut words = Words::new(args);
    let mut text: Vec<String> = Vec::new();
    while let Some(word) = words.next() {
        let (name, inline) = match word {
            Word::Option(name, inline) => (name, inline),
            Word::Plain(plain) => {
                text.push(plain);
                continue;
            }
        };
        match name.as_str() {
            "help" => parsed.help = true,
            "to" => parsed.to = Some(words.value(&name, inline)?),
            "nonce" => parsed.nonce = Some(words.value(&name, inline)?),
            "flush" => {
                no_value(&name, &inline)?;
                parsed.flush = true;
            }
            "notify" => {
                no_value(&name, &inline)?;
                parsed.notify = true;
            }
            _ => {
                if !settings_option(&mut parsed.overrides, &mut words, &name, inline)? {
                    return Err(unknown("send", &name));
                }
            }
        }
    }
    parsed.message = text.join(" ");
    if parsed.flush
        && (!parsed.message.is_empty()
            || parsed.to.is_some()
            || parsed.nonce.is_some()
            || parsed.notify)
    {
        return Err(CoorError::Usage(
            "--flush takes no message, --to, --nonce or --notify".into(),
        ));
    }
    if parsed.message.is_empty() && !parsed.help && !parsed.flush {
        return Err(CoorError::Usage(
            "coor send needs a message; run 'coor send --help'".into(),
        ));
    }
    Ok(parsed)
}

/// The most characters of a `--reason` (docs/protocol.md, sections 7 and 13).
pub const MAX_REASON_CHARS: usize = 200;

/// Check the value of `--reason`: one line of 1 to 200 characters. The
/// broker has the same rule, and it also refuses a reason with a token.
pub fn reason(text: String) -> Result<String, CoorError> {
    let count = text.chars().count();
    if text.trim().is_empty() || count > MAX_REASON_CHARS || text.chars().any(char::is_control) {
        return Err(CoorError::Usage(format!(
            "the option --reason needs one line of 1 to {MAX_REASON_CHARS} characters"
        )));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|w| w.to_string()).collect()
    }

    #[test]
    fn monitor_options() {
        let args = parse_monitor(&words(&[
            "--once",
            "--all",
            "--from",
            "12",
            "--channel=a/b",
        ]))
        .unwrap();
        assert!(args.once && args.all);
        assert_eq!(args.from, Some(12));
        assert_eq!(args.channels, ["a/b"]);
        assert_eq!(parse_monitor(&[]).unwrap(), MonitorArgs::default());
        assert!(parse_monitor(&words(&["--help"])).unwrap().help);
    }

    #[test]
    fn monitor_refuses_bad_words() {
        for bad in [
            vec!["--frm", "1"],
            vec!["--from"],
            vec!["--from", "x"],
            vec!["--from", "-1"],
            vec!["--once=yes"],
            vec!["extra"],
        ] {
            let err = parse_monitor(&words(&bad)).unwrap_err();
            assert_eq!(err.exit_code(), 2, "{bad:?}");
        }
    }

    #[test]
    fn send_options_and_message() {
        let args = parse_send(&words(&["--to", "group:worker", "main", "is", "green"])).unwrap();
        assert_eq!(args.to.as_deref(), Some("group:worker"));
        assert_eq!(args.message, "main is green");
        assert_eq!(args.nonce, None);
        let args = parse_send(&words(&["--nonce=retry-key_0001", "again"])).unwrap();
        assert_eq!(args.nonce.as_deref(), Some("retry-key_0001"));
        assert_eq!(
            parse_send(&words(&["x", "--nonce"]))
                .unwrap_err()
                .exit_code(),
            2
        );
        let args = parse_send(&words(&[
            "--home",
            "/x",
            "--worker-url",
            "https://a.dev",
            "--agent-id",
            "me",
            "--",
            "--not-an-option",
        ]))
        .unwrap();
        assert_eq!(args.message, "--not-an-option");
        assert_eq!(args.overrides.home.as_deref(), Some("/x"));
        assert_eq!(args.overrides.worker_url.as_deref(), Some("https://a.dev"));
        assert_eq!(args.overrides.agent_id.as_deref(), Some("me"));
    }

    #[test]
    fn send_needs_a_message() {
        assert_eq!(parse_send(&[]).unwrap_err().exit_code(), 2);
        assert_eq!(parse_send(&words(&["--to"])).unwrap_err().exit_code(), 2);
        assert_eq!(
            parse_send(&words(&["--bogus", "x"]))
                .unwrap_err()
                .exit_code(),
            2
        );
        assert!(parse_send(&words(&["--help"])).unwrap().help);
    }

    #[test]
    fn send_notify_is_a_flag_without_a_value_and_not_for_flush() {
        assert!(!parse_send(&words(&["hello"])).unwrap().notify);
        let args = parse_send(&words(&["--notify", "--to", "all", "release", "out"])).unwrap();
        assert!(args.notify);
        assert_eq!(args.message, "release out");
        for bad in [
            vec!["--notify=yes", "hello"],
            vec!["--flush", "--notify"],
            vec!["--notify"],
        ] {
            let err = parse_send(&words(&bad)).unwrap_err();
            assert_eq!(err.exit_code(), 2, "{bad:?}");
        }
        assert_eq!(
            parse_send(&words(&["--", "--notify"])).unwrap(),
            SendArgs {
                message: "--notify".into(),
                ..SendArgs::default()
            }
        );
    }
}
