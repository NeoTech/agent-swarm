//! The command line of `coor runner` (NeoTech/agent-swarm#304): one table of the subcommands and their options, read with the word reader of args.rs.

use std::collections::BTreeMap;

use crate::args::{no_value, settings_option, unknown, Word, Words};
use crate::error::CoorError;
use crate::settings::Overrides;

pub const USAGE: &str = "\
Usage: coor runner <command> [options] [settings]

Ephemeral GitHub Actions runners for the repository of the channel. The
creating agent has the GitHub token. The broker sees no runner secret.

On the runner host (its own OS user, a token with the role worker):
  key                      show the key fingerprint of this settings folder
  enrol --creator <agent> --creator-fingerprint <hex>
                           publish the key and trust one creating agent
  add --labels a,b --runner-dir <dir> [--ttl <seconds>] [--interactive]
                           get one runner, run one job, remove the runner.
                           <dir> has an unpacked actions/runner release
  remove <runner name>     end a runner of this host
  unenrol                  end the approval of this host

For an admin or a channel-admin:
  config [--creator <agent>] [--labels a,b] [--label-events e,f]
         [--max-per-host n] [--max-per-channel n] [--creates-per-hour n]
         [--runner-group <id>] [--off]
         [--protected a] [--wide-permission --confirm <owner/repo>]
         [--no-wide-permission]
                           show or change the settings of the channel.
                           --protected and the wide permission need an admin
  approve <host> --fingerprint <hex> [--labels a,b] [--max n] [--days n]
                           approve a host; read the fingerprint on the host
  grant <host> --label <label>
                           the second approval, for a protected label (admin)
  revoke <host> --reason <text>
                           end the approval and each runner of a host
  labels <runner name> --add a,b | --remove a,b | --set a,b [--interactive]
                           change the labels of an existing runner
  (add and labels take --interactive: ask on a terminal for omitted values,
   show a summary and confirm before writing)

On the creating agent (its own OS user, a token with the role admin or
channel-admin):
  token                    store the fine-grained GitHub token (hidden prompt)
  pin <host> --fingerprint <hex>
                           trust the key of one host; read it on the host
  serve [--once] [--interval <seconds>]
                           make, delete and change the runners that wait

For each reader:
  list [--json]            the settings, hosts and runners, with their labels
";

/// The name, the count of plain words, the options with a value and the flags.
type Spec = (
    &'static str,
    usize,
    &'static [&'static str],
    &'static [&'static str],
);

const SPECS: [Spec; 15] = [
    ("token", 0, &[], &[]),
    ("key", 0, &[], &[]),
    ("enrol", 0, &["creator", "creator-fingerprint"], &[]),
    ("unenrol", 0, &[], &[]),
    ("add", 0, &["labels", "runner-dir", "ttl"], &["interactive"]),
    ("remove", 1, &[], &[]),
    (
        "config",
        0,
        &[
            "creator",
            "labels",
            "label-events",
            "max-per-host",
            "max-per-channel",
            "creates-per-hour",
            "runner-group",
            "protected",
            "confirm",
        ],
        &["off", "wide-permission", "no-wide-permission"],
    ),
    ("approve", 1, &["fingerprint", "labels", "max", "days"], &[]),
    ("grant", 1, &["label"], &[]),
    ("revoke", 1, &["reason"], &[]),
    ("labels", 1, &["add", "remove", "set"], &["interactive"]),
    ("pin", 1, &["fingerprint"], &[]),
    ("serve", 0, &["interval"], &["once"]),
    ("list", 0, &[], &["json"]),
    ("hosts", 0, &[], &[]),
];

/// One parsed command line.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Args {
    pub command: &'static str,
    pub overrides: Overrides,
    /// The one plain word: a host or a runner name.
    pub name: String,
    options: BTreeMap<String, String>,
}

impl Args {
    pub(super) fn has(&self, name: &str) -> bool {
        self.options.contains_key(name)
    }

    pub(super) fn text(&self, name: &str) -> Option<&str> {
        self.options.get(name).map(String::as_str)
    }

    pub(super) fn needed(&self, name: &str) -> Result<&str, CoorError> {
        self.text(name).ok_or_else(|| {
            CoorError::Usage(format!(
                "coor runner {} needs --{name}; --interactive asks for it on a terminal",
                self.command
            ))
        })
    }

    pub(super) fn set(&mut self, name: &str, value: String) {
        self.options.insert(name.to_string(), value);
    }

    pub(super) fn number(&self, name: &str) -> Result<Option<u64>, CoorError> {
        self.text(name)
            .map(|text| {
                text.parse()
                    .map_err(|_| CoorError::Usage(format!("--{name} needs a whole number")))
            })
            .transpose()
    }

    /// A list with commas in lower case, sorted and with no repeated item. "" is the empty list.
    pub(super) fn list(&self, name: &str) -> Result<Option<Vec<String>>, CoorError> {
        let Some(text) = self.text(name) else {
            return Ok(None);
        };
        parse_list(name, text).map(Some)
    }
}

pub(super) fn parse_list(name: &str, text: &str) -> Result<Vec<String>, CoorError> {
    let mut items: Vec<String> = text
        .split(',')
        .map(|item| item.trim().to_ascii_lowercase())
        .filter(|item| !item.is_empty())
        .collect();
    items.sort();
    items.dedup();
    let good = |item: &String| {
        item.len() <= 64
            && item.starts_with(|c: char| c.is_ascii_alphanumeric())
            && item
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    };
    if items.iter().all(good) {
        Ok(items)
    } else {
        Err(CoorError::Usage(format!(
            "--{name} needs names of a-z 0-9 . _ - with a comma between them"
        )))
    }
}

/// Parse the words after `coor runner`. `Ok(None)` asks for the help text.
pub(super) fn parse(args: &[String]) -> Result<Option<Args>, CoorError> {
    let Some(first) = args.first() else {
        return Ok(None);
    };
    if matches!(first.as_str(), "help" | "--help" | "-h") {
        return Ok(None);
    }
    let (command, plain, valued, flags) =
        SPECS
            .into_iter()
            .find(|spec| spec.0 == first.as_str())
            .ok_or_else(|| CoorError::Usage("unknown command; run 'coor runner --help'".into()))?;
    let mut parsed = Args {
        command,
        ..Args::default()
    };
    let mut names = Vec::new();
    let mut words = Words::new(&args[1..]);
    while let Some(word) = words.next() {
        let (name, inline) = match word {
            Word::Plain(text) => {
                names.push(text);
                continue;
            }
            Word::Option(name, inline) => (name, inline),
        };
        if name == "help" {
            return Ok(None);
        }
        let value = if flags.contains(&name.as_str()) {
            no_value(&name, &inline)?;
            String::new()
        } else if valued.contains(&name.as_str()) {
            words.value(&name, inline)?
        } else if settings_option(&mut parsed.overrides, &mut words, &name, inline)? {
            continue;
        } else {
            return Err(unknown("runner", &name));
        };
        if parsed.options.insert(name.clone(), value).is_some() {
            return Err(CoorError::Usage(format!("--{name} was given twice")));
        }
    }
    let allow_missing_name = plain == 1 && parsed.has("interactive") && names.is_empty();
    if names.len() != plain && !allow_missing_name {
        return Err(CoorError::Usage(match plain {
            0 => format!("coor runner {command} takes no name"),
            _ if command == "labels" => {
                "coor runner labels needs one name; --interactive asks for it on a terminal".into()
            }
            _ => format!("coor runner {command} needs one name"),
        }));
    }
    parsed.name = names.pop().unwrap_or_default();
    Ok(Some(parsed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(line: &str) -> Result<Option<Args>, CoorError> {
        let words: Vec<String> = line.split_whitespace().map(String::from).collect();
        parse(&words)
    }

    #[test]
    fn each_command_is_in_the_usage_and_reads_its_options() {
        for spec in SPECS {
            assert!(
                USAGE.contains(&format!("\n  {}", spec.0)) || spec.0 == "hosts",
                "{}",
                spec.0
            );
        }
        let args = run("labels nm-01 --add=Cut,pr-test,cut --channel a/b")
            .unwrap()
            .unwrap();
        assert_eq!((args.command, args.name.as_str()), ("labels", "nm-01"));
        assert_eq!(args.list("add").unwrap().unwrap(), ["cut", "pr-test"]);
        assert_eq!(args.list("set").unwrap(), None);
        assert_eq!(args.overrides.channel.as_deref(), Some("a/b"));
        let args = run("config --max-per-host 4 --wide-permission")
            .unwrap()
            .unwrap();
        assert_eq!(args.number("max-per-host").unwrap(), Some(4));
        assert!(args.has("wide-permission") && !args.has("off"));
        assert!(args.needed("creator").is_err());
        for help in ["", "--help", "help", "add --help"] {
            assert_eq!(run(help).unwrap(), None, "{help}");
        }
    }

    #[test]
    fn bad_lines_are_usage_errors() {
        for bad in [
            "frob",
            "add --frob 1",
            "labels",
            "labels a b --add c",
            "list extra",
            "list --json=1",
            "add --labels a --labels b",
            "approve h --fingerprint",
        ] {
            assert_eq!(run(bad).unwrap_err().exit_code(), 2, "{bad}");
        }
        let args = run("add --labels a;b --ttl x").unwrap().unwrap();
        assert!(args.list("labels").is_err() && args.number("ttl").is_err());
        let add_i = run("add --interactive").unwrap().unwrap();
        assert!(add_i.has("interactive"));
        let labels_i = run("labels --interactive").unwrap().unwrap();
        assert!(labels_i.has("interactive") && labels_i.name.is_empty());
        assert!(run("labels")
            .unwrap_err()
            .to_string()
            .contains("--interactive"));
        assert!(run("list --interactive").is_err());
    }
}
