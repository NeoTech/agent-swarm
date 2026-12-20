//! `coor doctor --github` (NeoTech/agent-swarm#522, item 4): what the GitHub login of this shell can do to the default branch, from the public GitHub REST API docs (repositories, branches, rules), read through `gh api`.

use std::io::Write;
use std::time::Duration;

use serde_json::Value;

use crate::error::CoorError;
use crate::issue_source::{run_program, ENV_GH};

const GH_TIMEOUT: Duration = Duration::from_secs(30);

/// One read of the GitHub API: the path gives the JSON text of the answer.
type Read<'a> = &'a dyn Fn(&str) -> Result<String, CoorError>;

/// Check the repository of the channel with `gh` (or the program of `COOR_GH`).
pub fn check(
    channel: &str,
    env: &dyn Fn(&str) -> Option<String>,
    diag: &mut dyn Write,
) -> Result<String, CoorError> {
    let program = env(ENV_GH)
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "gh".into());
    report(channel, diag, &|path| {
        run_program(&program, &["api".into(), path.into()], GH_TIMEOUT)
    })
}

fn json(read: Read, path: &str) -> Result<Value, CoorError> {
    serde_json::from_str(&read(path)?)
        .map_err(|_| CoorError::Protocol(format!("GitHub gave no JSON answer for {path}")))
}

/// A branch name as one part of a path.
fn path_part(name: &str) -> String {
    name.bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

fn report(repo: &str, diag: &mut dyn Write, read: Read) -> Result<String, CoorError> {
    let found = json(read, &format!("repos/{repo}"))?;
    let (Some(permissions), Some(branch)) = (
        found["permissions"].as_object(),
        found["default_branch"].as_str(),
    ) else {
        return Err(CoorError::Protocol(format!(
            "the GitHub answer for {repo} has no permissions or no default branch; is the GitHub CLI logged in?"
        )));
    };
    // A "no" needs a stated false: a missing permission is never a pass. `maintain`
    // gives `push` too, so `admin` and `push` must be there.
    let (Some(admin), Some(push)) = (
        permissions.get("admin").and_then(Value::as_bool),
        permissions.get("push").and_then(Value::as_bool),
    ) else {
        return Err(CoorError::Protocol(format!(
            "the GitHub answer for {repo} does not say if this login can push or is an admin"
        )));
    };
    let maintain = permissions.get("maintain").and_then(Value::as_bool) == Some(true);
    if !admin && !maintain && !push {
        return Ok("github_push=no\ngithub_merge=no\n".into());
    }
    let part = path_part(branch);
    let protected = json(read, &format!("repos/{repo}/branches/{part}"))?["protected"] == true;
    let rules = json(read, &format!("repos/{repo}/rules/branches/{part}"))?;
    let needs_pr = rules.as_array().is_some_and(|rules| {
        rules
            .iter()
            .any(|rule| rule["type"] == "pull_request" || rule["type"] == "update")
    });
    let mut warn = |text: String| {
        writeln!(diag, "coor doctor: {text}")
            .map_err(|err| CoorError::Io(format!("cannot write to stderr: {err}")))
    };
    let push = if needs_pr {
        "pull-request"
    } else if protected {
        // The classic protection: only an admin can read what it asks for.
        warn(format!(
            "the branch {branch} of {repo} is protected, but this login cannot read if a direct push is refused: check the branch protection"
        ))?;
        "protected"
    } else {
        warn(format!(
            "this GitHub login can push directly to the branch {branch} of {repo}: add a branch rule that needs a pull request"
        ))?;
        "yes"
    };
    warn(format!(
        "this GitHub login can merge pull requests of {repo} when the branch rules allow it: for an agent that must not merge, use an account with no write access and a fork, or ask for a review that the agent cannot give"
    ))?;
    if admin {
        warn(format!(
            "this GitHub login is an admin of {repo}: it can change or bypass the branch rules. Do not give it to an agent"
        ))?;
    }
    Ok(format!("github_push={push}\ngithub_merge=yes\n"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    /// The report for these answers, and the text on stderr.
    fn run(permissions: &str, protected: bool, rules: &str) -> (Result<String, CoorError>, String) {
        let mut diag = Vec::new();
        let read = |path: &str| match path {
            "repos/o/r" => Ok(format!(
                r#"{{"default_branch":"rel/1","permissions":{permissions}}}"#
            )),
            "repos/o/r/branches/rel%2F1" => Ok(format!(r#"{{"protected":{protected}}}"#)),
            "repos/o/r/rules/branches/rel%2F1" => Ok(rules.to_string()),
            _ => panic!("{path}"),
        };
        let text = report("o/r", &mut diag, &read);
        (text, String::from_utf8(diag).unwrap())
    }

    #[test]
    fn a_login_with_no_write_access_is_clean() {
        let (text, diag) = run(r#"{"admin":false,"push":false,"pull":true}"#, false, "[]");
        assert_eq!(text.unwrap(), "github_push=no\ngithub_merge=no\n");
        assert_eq!(diag, "");
    }

    #[test]
    fn a_login_that_can_push_or_merge_gets_a_warning() {
        let push = r#"{"admin":false,"push":true}"#;
        let (text, diag) = run(push, false, "[]");
        assert_eq!(text.unwrap(), "github_push=yes\ngithub_merge=yes\n");
        assert!(
            diag.contains("can push directly to the branch rel/1"),
            "{diag}"
        );
        assert!(diag.contains("can merge pull requests"), "{diag}");
        assert!(!diag.contains("is an admin"), "{diag}");

        let (text, diag) = run(push, false, r#"[{"type":"pull_request"}]"#);
        assert_eq!(
            text.unwrap(),
            "github_push=pull-request\ngithub_merge=yes\n"
        );
        assert!(!diag.contains("directly"), "{diag}");

        // Classic protection does not say if a direct push is refused.
        let (text, diag) = run(push, true, r#"[{"type":"non_fast_forward"}]"#);
        assert_eq!(text.unwrap(), "github_push=protected\ngithub_merge=yes\n");
        assert!(diag.contains("cannot read"), "{diag}");

        let (_, diag) = run(r#"{"admin":true,"push":true}"#, true, "[]");
        assert!(diag.contains("is an admin of o/r"), "{diag}");
    }

    #[test]
    fn an_answer_that_is_not_complete_is_an_error_and_never_a_pass() {
        let (text, _) = run("null", false, "[]");
        assert!(text.unwrap_err().to_string().contains("no permissions"));
        // An empty or a part permissions object gives no "no".
        for permissions in ["{}", r#"{"admin":false}"#, r#"{"push":false}"#] {
            let (text, _) = run(permissions, false, "[]");
            let err = text.unwrap_err().to_string();
            assert!(err.contains("does not say"), "{permissions}: {err}");
        }
        let failed = report("o/r", &mut Vec::new(), &|_| Ok("no json".into()));
        assert!(failed.is_err());
    }
}
