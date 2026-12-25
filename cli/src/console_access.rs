//! `coor admin console allow|deny|list`: the console allow-list of one channel (NeoTech/agent-swarm#121); route from docs/protocol.md, broker HTTP calls use RFC 9110.
use crate::args::{no_value, settings_option, unknown, Word, Words, SETTINGS_USAGE};
use crate::error::CoorError;
use crate::{credentials, http, settings};
use serde_json::{json, Value};
use std::io::Write;

pub const USAGE: &str = "\
Usage: coor admin console allow <github-login> [settings]
       coor admin console deny <github-login> [settings]
       coor admin console list [settings]

The console allow-list of the channel (--channel). A GitHub login on the
list can open a console session with push (write) permission on the
repository. GitHub must still report write access at each sign-in, refresh
and permission check. The first sign-in binds the GitHub account id to the
entry. admin and maintain do not need the list. After deny, the next
request of each session of the login checks GitHub: a session with only
push ends, and so does a session when GitHub does not answer. Only the
admin secret or an admin token can change the list; a channel-admin token
can list it. list prints: login, GitHub id (- before the first sign-in),
added at, added by.
";

#[derive(Debug, PartialEq, Eq)]
enum Action {
    Allow(String),
    Deny(String),
    List,
}

struct Options {
    settings: settings::Overrides,
    action: Action,
}

/// True for a GitHub login: 1 to 39 letters, digits and inner hyphens (`githubLogin` of worker/src/github_login.ts).
pub fn is_github_login(text: &str) -> bool {
    let bytes = text.as_bytes();
    (1..=39).contains(&bytes.len())
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'-')
        && bytes.first() != Some(&b'-')
        && bytes.last() != Some(&b'-')
}

/// True for a UTC time as the broker writes it (`2026-12-02T10:00:00.000Z`): digits, `-`, `:`, `.`, `T` and a final `Z`.
fn is_utc_time(text: &str) -> bool {
    (20..=30).contains(&text.len())
        && text.ends_with('Z')
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'-' | b':' | b'.' | b'T' | b'Z'))
}

fn parse(args: &[String]) -> Result<Option<Options>, CoorError> {
    let mut settings = settings::Overrides::default();
    let mut plain = Vec::new();
    let mut words = Words::new(args);
    while let Some(word) = words.next() {
        match word {
            Word::Plain(value) => plain.push(value),
            Word::Option(name, inline) if name == "help" => {
                no_value(&name, &inline)?;
                return Ok(None);
            }
            Word::Option(name, inline) => {
                if !settings_option(&mut settings, &mut words, &name, inline)? {
                    return Err(unknown("admin console", &name));
                }
            }
        }
    }
    let action = match plain.as_slice() {
        [] => return Ok(None),
        [word] if word == "list" => Action::List,
        [word, login] if word == "allow" || word == "deny" => {
            if !is_github_login(login) {
                return Err(CoorError::Usage("invalid GitHub login".into()));
            }
            if word == "allow" {
                Action::Allow(login.clone())
            } else {
                Action::Deny(login.clone())
            }
        }
        _ => return Err(CoorError::Usage(USAGE.into())),
    };
    Ok(Some(Options { settings, action }))
}

pub fn run(
    args: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    out: &mut dyn Write,
) -> Result<(), CoorError> {
    let Some(options) = parse(args)? else {
        return write(out, &format!("{USAGE}\n{SETTINGS_USAGE}"));
    };
    let settings = settings::load(&options.settings, env)?;
    let token = credentials::load_admin(&settings.home, &settings.channel, &settings.endpoint)?;
    let client = http::Client::new(&settings.endpoint, &settings.channel, &token);
    let (login, allow) = match options.action {
        Action::List => {
            let answer = client.get_json("login/console")?;
            let rows = answer["logins"]
                .as_array()
                .ok_or_else(|| CoorError::Protocol("invalid console allow-list".into()))?;
            if rows.is_empty() {
                return write(out, "The console allow-list is empty.\n");
            }
            for row in rows {
                let login = row["login"].as_str().filter(|l| is_github_login(l));
                let at = row["added_at"].as_str().filter(|at| is_utc_time(at));
                let by = row["added_by"].as_str();
                let id = match &row["github_id"] {
                    Value::Null => Some("-".to_owned()),
                    Value::Number(n) => n.as_u64().filter(|n| *n > 0).map(|n| n.to_string()),
                    _ => None,
                };
                let (Some(login), Some(at), Some(by), Some(id)) = (login, at, by, id) else {
                    return Err(CoorError::Protocol(
                        "invalid console allow-list entry".into(),
                    ));
                };
                // The actor comes from the broker: keep it on one line.
                let by: String = by.chars().filter(|c| !c.is_control()).collect();
                write(out, &format!("{login}\t{id}\t{at}\t{by}\n"))?;
            }
            return Ok(());
        }
        Action::Allow(login) => (login, true),
        Action::Deny(login) => (login, false),
    };
    let answer = client.post_json("login/console", &json!({"login": login, "allow": allow}))?;
    if answer["allowed"].as_bool() != Some(allow) {
        return Err(CoorError::Protocol(
            "the console allow-list answer has no valid saved value".into(),
        ));
    }
    let changed = answer["changed"].as_bool().ok_or_else(|| {
        CoorError::Protocol("the console allow-list answer has no valid changed flag".into())
    })?;
    let text = match (allow, changed) {
        (true, true) => format!("{login} is on the console allow-list.\n"),
        (true, false) => format!("{login} was already on the console allow-list.\n"),
        (false, true) => format!("{login} is removed from the console allow-list.\n"),
        (false, false) => format!("{login} was not on the console allow-list.\n"),
    };
    write(out, &text)
}

fn write(out: &mut dyn Write, text: &str) -> Result<(), CoorError> {
    out.write_all(text.as_bytes())
        .map_err(|_| CoorError::Io("cannot write console allow-list output".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| word.to_string()).collect()
    }
    #[test]
    fn console_access_arguments() {
        let parsed = |words: &[&str]| parse(&args(words)).unwrap().unwrap().action;
        assert_eq!(
            parsed(&["allow", "ExampleUser"]),
            Action::Allow("ExampleUser".into())
        );
        assert_eq!(parsed(&["deny", "a-b"]), Action::Deny("a-b".into()));
        assert_eq!(parsed(&["list", "--channel", "o/r"]), Action::List);
        for words in [
            vec!["allow"],
            vec!["deny"],
            vec!["list", "extra"],
            vec!["allow", "-bad"],
            vec!["allow", "bad-"],
            vec!["allow", "bad/login"],
            vec!["allow", "ExampleUser", "extra"],
            vec!["remove", "ExampleUser"],
            vec!["allow", "ExampleUser", "--unknown"],
        ] {
            assert!(parse(&args(&words)).is_err(), "{words:?}");
        }
        assert!(parse(&args(&["allow", &"a".repeat(40)])).is_err());
        assert!(parse(&args(&["--help"])).unwrap().is_none());
        assert!(parse(&args(&[])).unwrap().is_none());
    }
}
