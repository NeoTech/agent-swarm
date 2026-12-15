//! Options of `coor install`; command form from NeoTech/agent-swarm#4, and the rule of NeoTech/agent-swarm#19 (item 2) that a token is never on a command line.

use crate::args::{Word, Words};
use crate::error::CoorError;

/// The default name of the Worker script.
pub const DEFAULT_WORKER_NAME: &str = "coor-broker";
/// The default folder of the built Worker, from the repository root.
pub const DEFAULT_BUNDLE_DIR: &str = "worker/dist";

/// The usage text of `coor install`.
pub const INSTALL_USAGE: &str = "\
Usage: coor install [--account <name>] [--name <worker>] [--bundle <folder> | --release <tag>]
                    [--dry-run] [--force] [--rollback] [--home <folder>] [--interactive]

Deploy the broker to your own Cloudflare account with the Cloudflare REST API.

  --account <name>   the entry of cloudflare.json to use (not necessary when
                     the file has one entry)
  --name <worker>    the name of the Worker (default: coor-broker)
  --bundle <folder>  the folder with the built Worker (default: worker/dist;
                     build it with 'npm ci && npm run build' in worker/)
  --release <tag>    download and verify the Worker archive of a release
  --dry-run          print the API calls (method and path) and make no call
  --force            deploy over a newer version, over a Worker that coor did
                     not install, with a Worker build of a different version,
                     or with a new admin secret for a deployed Worker
  --rollback         activate the version that was active before the last
                     install
  --home <folder>    COOR_HOME   the settings folder (default ~/.coor)
  --interactive      ask on the terminal for each value that no flag gives,
                     show a summary and confirm before a deploy or rollback.
                     Without it, coor asks nothing. No token is ever asked
                     or shown.

The Cloudflare API token is read only from the file 'cloudflare.json' in the
settings folder (mode 0600 on Unix, private ACL on Windows). The file is a JSON list:
  [{\"name\": \"...\", \"account_id\": \"...\", \"api_token\": \"...\"}]
No option takes a token. The admin secret of the broker goes to the file
'credentials-admin' in the settings folder. It is never printed.
";

/// The parsed options of `coor install`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallArgs {
    pub home: Option<String>,
    pub account: Option<String>,
    pub name: String,
    pub bundle: String,
    pub release: Option<String>,
    pub dry_run: bool,
    pub force: bool,
    pub rollback: bool,
    pub help: bool,
    pub interactive: bool,
    pub name_given: bool,
    pub bundle_given: bool,
}

impl Default for InstallArgs {
    fn default() -> InstallArgs {
        InstallArgs {
            home: None,
            account: None,
            name: DEFAULT_WORKER_NAME.to_string(),
            bundle: DEFAULT_BUNDLE_DIR.to_string(),
            release: None,
            dry_run: false,
            force: false,
            rollback: false,
            help: false,
            interactive: false,
            name_given: false,
            bundle_given: false,
        }
    }
}

/// True for a Worker script name that is safe in a URL path and a host name:
/// 1 to 63 characters of a-z 0-9 and `-`, with a letter or a digit at each end.
pub fn is_worker_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    let edge = |b: &u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    (1..=63).contains(&bytes.len())
        && bytes.first().is_some_and(edge)
        && bytes.last().is_some_and(edge)
        && bytes.iter().all(|b| edge(b) || *b == b'-')
}

fn flag(name: &str, inline: &Option<String>) -> Result<bool, CoorError> {
    match inline {
        None => Ok(true),
        Some(_) => Err(CoorError::Usage(format!(
            "the option --{name} takes no value"
        ))),
    }
}

/// Parse the words after `coor install`. No error text holds the value of an
/// option or a plain word, because a person can put a token there by mistake.
pub fn parse_install(words: &[String]) -> Result<InstallArgs, CoorError> {
    let mut parsed = InstallArgs::default();
    let mut words = Words::new(words);
    while let Some(word) = words.next() {
        let (name, inline) = match word {
            Word::Option(name, inline) => (name, inline),
            Word::Plain(_) => {
                return Err(CoorError::Usage(
                    "coor install takes options only; run 'coor install --help'".into(),
                ))
            }
        };
        match name.as_str() {
            "help" => parsed.help = flag(&name, &inline)?,
            "interactive" => parsed.interactive = flag(&name, &inline)?,
            "dry-run" => parsed.dry_run = flag(&name, &inline)?,
            "force" => parsed.force = flag(&name, &inline)?,
            "rollback" => parsed.rollback = flag(&name, &inline)?,
            "home" => parsed.home = Some(words.value(&name, inline)?),
            "account" => parsed.account = Some(words.value(&name, inline)?),
            "release" => {
                let tag = words.value(&name, inline)?;
                crate::release::check_tag(&tag)?;
                parsed.release = Some(tag);
            }
            "bundle" => {
                parsed.bundle = words.value(&name, inline)?;
                parsed.bundle_given = true;
            }
            "name" => {
                let value = words.value(&name, inline)?;
                if !is_worker_name(&value) {
                    return Err(CoorError::Usage(
                        "bad --name: use 1 to 63 characters of a-z 0-9 and -, and start and end with a letter or a digit".into(),
                    ));
                }
                parsed.name = value;
                parsed.name_given = true;
            }
            "token" | "cf-token" | "api-token" | "admin-secret" | "secret" => {
                return Err(CoorError::Usage(
                    "no option takes a token or a secret: a command line is visible to other programs. Put the Cloudflare API token in the file cloudflare.json of the settings folder".into(),
                ))
            }
            _ => {
                // The name can be a mistyped secret, so it is not shown.
                return Err(CoorError::Usage(
                    "unknown option; run 'coor install --help'".into(),
                ));
            }
        }
    }
    if parsed.release.is_some() && (parsed.rollback || parsed.bundle != DEFAULT_BUNDLE_DIR) {
        return Err(CoorError::Usage(
            "--release cannot be used with --bundle or --rollback".into(),
        ));
    }
    if parsed.rollback && parsed.force {
        return Err(CoorError::Usage(
            "--rollback and --force do not go together".into(),
        ));
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(words: &[&str]) -> Result<InstallArgs, CoorError> {
        let words: Vec<String> = words.iter().map(|w| w.to_string()).collect();
        parse_install(&words)
    }

    #[test]
    fn defaults_and_each_option() {
        assert_eq!(parse(&[]).unwrap(), InstallArgs::default());
        let parsed = parse(&[
            "--account",
            "test",
            "--name=my-broker",
            "--bundle",
            "out",
            "--dry-run",
            "--force",
            "--home",
            "/h",
        ])
        .unwrap();
        assert_eq!(parsed.account.as_deref(), Some("test"));
        assert_eq!(parsed.name, "my-broker");
        assert_eq!(parsed.bundle, "out");
        assert_eq!(parsed.home.as_deref(), Some("/h"));
        assert!(parsed.dry_run && parsed.force && !parsed.rollback);
        assert!(parse(&["--rollback"]).unwrap().rollback);
        assert!(parse(&["-h"]).unwrap().help);
    }

    #[test]
    fn no_error_text_shows_a_word_of_the_command_line() {
        let secret = "FAKE-argv-secret-0001";
        for words in [
            vec![secret],
            vec!["--cf-token", secret],
            vec!["--token", secret],
            vec![&format!("--api-token={secret}")[..]],
            vec![&format!("--{secret}")[..]],
            vec!["--name", secret],
            vec![&format!("--dry-run={secret}")[..]],
        ] {
            let err = parse(&words).unwrap_err();
            assert_eq!(err.exit_code(), 2);
            assert!(!err.to_string().contains(secret), "{err}");
        }
        assert!(parse(&["--cf-token", "x"])
            .unwrap_err()
            .to_string()
            .contains("cloudflare.json"));
    }

    #[test]
    fn release_selection_is_checked() {
        assert_eq!(
            parse(&["--release", "v0.1.0"]).unwrap().release.as_deref(),
            Some("v0.1.0")
        );
        for words in [
            vec!["--release", "latest"],
            vec!["--release", "v0.1.0", "--bundle", "out"],
            vec!["--release", "v0.1.0", "--rollback"],
        ] {
            assert!(parse(&words).is_err());
        }
    }

    #[test]
    fn worker_names() {
        for good in ["coor-broker", "a", "a1", "0-9"] {
            assert!(is_worker_name(good), "{good}");
        }
        for bad in [
            "",
            "-a",
            "a-",
            "A",
            "a_b",
            "a.b",
            "a/b",
            "a b",
            &"a".repeat(64)[..],
        ] {
            assert!(!is_worker_name(bad), "{bad}");
        }
        assert!(parse(&["--rollback", "--force"]).is_err());
        assert!(parse(&["--account"]).is_err());
        assert!(parse(&["--interactive"]).unwrap().interactive);
        assert!(!parse(&["--interactive"]).unwrap().name_given);
        assert!(parse(&["--name", "a"]).unwrap().name_given);
        assert!(parse(&["--bundle", "out"]).unwrap().bundle_given);
    }
}
