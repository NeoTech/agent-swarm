// Unit tests: AGENTS.md permits unwrap, expect and panic in tests.
use std::collections::BTreeMap;
use std::sync::Mutex;

use serde_json::{json, Value};

use super::*;
use crate::repo_prune_github::NO_COMMIT;

const FORK: &str = "fleet/tool";
const NOW: i64 = 1_800_000_000;

fn words(items: &[&str]) -> Vec<String> {
    items.iter().map(|w| w.to_string()).collect()
}

fn sha(c: char) -> String {
    c.to_string().repeat(40)
}

/// A fake GitHub: the branches of one fork, their PRs, and `updateRefs`
/// that checks `beforeOid` as GitHub does.
#[derive(Default)]
struct Hub {
    refs: Mutex<BTreeMap<String, String>>,
    prs: Mutex<BTreeMap<String, Vec<Value>>>,
    bases: Mutex<Vec<String>>,
    /// Applied after the list was read: the branch gets this new tip.
    moves: Mutex<Vec<(String, String)>>,
    /// Applied after the list was read: the branch gets an open PR.
    opens: Mutex<Vec<String>>,
    updates: Mutex<usize>,
    not_fork: bool,
}

fn pr(number: u64, state: &str, branch: &str, head: char) -> Value {
    let closed = (state != "OPEN").then_some("2026-11-01T00:00:00Z");
    json!({"number": number, "state": state, "closedAt": closed, "headRefOid": sha(head),
        "headRefName": branch, "headRepository": {"nameWithOwner": "Fleet/Tool"}})
}

impl Hub {
    fn with(self, branch: &str, tip: char, prs: Vec<Value>) -> Hub {
        self.refs.lock().unwrap().insert(branch.into(), sha(tip));
        self.prs.lock().unwrap().insert(branch.into(), prs);
        self
    }

    fn node(&self, name: &str) -> Value {
        let Some(tip) = self.refs.lock().unwrap().get(name).cloned() else {
            return Value::Null;
        };
        let prs = self.prs.lock().unwrap().get(name).cloned();
        let prs = prs.unwrap_or_default();
        json!({"name": name, "target": {"oid": tip}, "branchProtectionRule": null,
            "associatedPullRequests": {"totalCount": prs.len(), "nodes": prs}})
    }

    fn repo(&self, extra: Value) -> Value {
        let mut repo = json!({"id": "R_1", "nameWithOwner": "Fleet/Tool", "isFork": !self.not_fork,
            "defaultBranchRef": {"name": "main"}});
        for (key, value) in extra.as_object().unwrap() {
            repo[key] = value.clone();
        }
        json!({"data": {"repository": repo}})
    }

    fn call(&self, args: &[String]) -> Result<String, CoorError> {
        if args[0] == "pr" {
            // `gh pr list --limit N` gives at most N PRs.
            let at = args.iter().position(|a| a == "--limit").unwrap();
            let limit: usize = args[at + 1].parse().unwrap();
            let bases = self.bases.lock().unwrap();
            let list: Vec<Value> = bases
                .iter()
                .take(limit)
                .map(|b| json!({"baseRefName": b}))
                .collect();
            return Ok(Value::Array(list).to_string());
        }
        assert_eq!(args[..2], words(&["api", "graphql"]));
        let value = |key: &str| {
            args.iter()
                .find_map(|a| a.strip_prefix(&format!("{key}=")))
                .unwrap_or_default()
                .to_string()
        };
        let query = value("query");
        let name = value("ref").replacen("refs/heads/", "", 1);
        if query.starts_with("mutation") {
            let (before, after) = (value("before"), value("after"));
            let mut refs = self.refs.lock().unwrap();
            let now = refs.get(&name).cloned().unwrap_or(NO_COMMIT.into());
            if value("id") != "R_1" || now != before {
                return Err(CoorError::Transport(
                    "gh: the ref is at another commit".into(),
                ));
            }
            if after == NO_COMMIT {
                refs.remove(&name);
            } else {
                refs.insert(name, after);
            }
            *self.updates.lock().unwrap() += 1;
            return Ok(json!({"data": {"updateRefs": {"clientMutationId": null}}}).to_string());
        }
        if query.contains("qualifiedName") {
            let count = self
                .bases
                .lock()
                .unwrap()
                .iter()
                .filter(|b| **b == name)
                .count();
            let extra = json!({"ref": self.node(&name), "pullRequests": {"totalCount": count}});
            return Ok(self.repo(extra).to_string());
        }
        // The list: one page for each branch, as `gh api --paginate` prints them.
        let names: Vec<String> = self.refs.lock().unwrap().keys().cloned().collect();
        let pages: Vec<String> = names
            .iter()
            .map(|n| {
                self.repo(json!({"refs": {"nodes": [self.node(n)]}}))
                    .to_string()
            })
            .collect();
        for (name, tip) in self.moves.lock().unwrap().drain(..) {
            self.refs.lock().unwrap().insert(name, tip);
        }
        for name in self.opens.lock().unwrap().drain(..) {
            let open = pr(99, "OPEN", &name, 'a');
            self.prs
                .lock()
                .unwrap()
                .entry(name)
                .or_default()
                .insert(0, open);
        }
        Ok(pages.concat())
    }

    fn has(&self, name: &str) -> bool {
        self.refs.lock().unwrap().contains_key(name)
    }

    fn updates(&self) -> usize {
        *self.updates.lock().unwrap()
    }
}

struct Home(std::path::PathBuf);

impl Home {
    fn new(name: &str) -> Home {
        let path =
            std::env::temp_dir().join(format!("coor-repo-prune-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        Home(path)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn go(hub: &Hub, home: &Home, args: &[&str]) -> (Result<u8, CoorError>, String) {
    let mut all = words(args);
    all.extend(words(&["--fork", FORK, "--home", home.0.to_str().unwrap()]));
    let mut out = Vec::new();
    let gh = |args: &[String]| hub.call(args);
    let code = run_with(&all, &|_| None, &mut out, &gh, NOW);
    (code, String::from_utf8(out).unwrap())
}

fn hub() -> Hub {
    Hub::default()
        .with("main", 'f', vec![])
        .with("done", 'a', vec![pr(1, "MERGED", "done", 'a')])
        .with("moved", 'b', vec![pr(2, "MERGED", "moved", 'a')])
        .with(
            "second",
            'a',
            vec![pr(4, "OPEN", "second", 'a'), pr(3, "MERGED", "second", 'a')],
        )
        .with("closed", 'c', vec![pr(5, "CLOSED", "closed", 'c')])
        .with("work", 'd', vec![])
}

#[test]
fn the_dry_run_lists_each_branch_with_its_reason_and_changes_nothing() {
    let (hub, home) = (hub(), Home::new("dry"));
    let (code, text) = go(&hub, &home, &["prune"]);
    assert_eq!(code, Ok(0));
    for line in [
        "dry run",
        "delete   done aaaaaaaaaaaa the head of merged PR #1",
        "keep     moved bbbbbbbbbbbb the tip is not the head of PR #2",
        "keep     second aaaaaaaaaaaa open PR #4 uses it",
        "keep     main ffffffffffff the default branch",
        "keep     work dddddddddddd no PR",
        "keep     closed cccccccccccc PR #5 closed without a merge",
        "1 to delete, 5 kept, 0 failed",
    ] {
        assert!(text.contains(line), "{line}\n{text}");
    }
    assert_eq!(hub.updates(), 0);
    assert!(!home.0.exists(), "a dry run writes no log");
}

#[test]
fn apply_deletes_logs_and_restore_brings_the_branches_back() {
    let (hub, home) = (hub(), Home::new("apply"));
    let (code, text) = go(&hub, &home, &["prune", "--apply", "--closed-days", "30"]);
    assert_eq!(code, Ok(0), "{text}");
    assert!(text.contains("2 deleted, 4 kept, 0 failed"), "{text}");
    assert!(!hub.has("done") && !hub.has("closed"));
    for name in ["main", "moved", "second", "work"] {
        assert!(hub.has(name), "{name}");
    }
    let log = std::fs::read_to_string(home.0.join(LOG_FILE)).unwrap();
    assert_eq!(log.lines().count(), 2);
    assert!(log.contains(&sha('a')) && log.contains(&sha('c')), "{log}");

    let (code, text) = go(&hub, &home, &["restore"]);
    assert_eq!(code, Ok(0));
    assert!(text.contains("2 to restore, 0 exist"), "{text}");
    assert!(!hub.has("done"), "a dry run restores nothing");
    let (code, _) = go(&hub, &home, &["restore", "--apply", "--branch", "done"]);
    assert_eq!(code, Ok(0));
    assert_eq!(hub.refs.lock().unwrap()["done"], sha('a'));
    assert!(!hub.has("closed"));
    // A branch that exists stays as it is, also at another tip.
    hub.refs.lock().unwrap().insert("done".into(), sha('e'));
    let (code, text) = go(&hub, &home, &["restore", "--apply"]);
    assert_eq!(code, Ok(0));
    assert!(text.contains("1 restored, 1 exist, 0 failed"), "{text}");
    assert_eq!(hub.refs.lock().unwrap()["done"], sha('e'));
    assert_eq!(hub.refs.lock().unwrap()["closed"], sha('c'));
    let (code, _) = go(&hub, &home, &["restore", "--branch", "work"]);
    assert_eq!(code.unwrap_err().exit_code(), 2);
}

#[test]
fn a_branch_that_changes_after_the_list_stays() {
    let (hub, home) = (hub(), Home::new("race"));
    hub.moves.lock().unwrap().push(("done".into(), sha('e')));
    hub.opens.lock().unwrap().push("closed".into());
    let (code, text) = go(&hub, &home, &["prune", "--apply", "--closed-days", "30"]);
    assert_eq!(code, Ok(0), "{text}");
    assert!(
        text.contains("skipped  done aaaaaaaaaaaa the tip moved"),
        "{text}"
    );
    assert!(
        text.contains("skipped  closed cccccccccccc open PR #99"),
        "{text}"
    );
    assert!(hub.has("done") && hub.has("closed"));
    assert_eq!(hub.updates(), 0);
}

/// The last window: the tip moves between the second read and the delete.
/// GitHub refuses the update because `beforeOid` is not the tip.
#[test]
fn a_move_after_the_second_read_is_refused_by_github() {
    let (hub, home) = (hub(), Home::new("cas"));
    let gh = |args: &[String]| {
        if args.iter().any(|a| a.starts_with("query=mutation")) {
            hub.refs.lock().unwrap().insert("done".into(), sha('e'));
        }
        hub.call(args)
    };
    let mut out = Vec::new();
    let args = words(&["prune", "--apply", "--fork", FORK, "--home"]);
    let args = [args, words(&[home.0.to_str().unwrap()])].concat();
    let code = run_with(&args, &|_| None, &mut out, &gh, NOW);
    let text = String::from_utf8(out).unwrap();
    assert_eq!(code, Ok(1), "{text}");
    assert!(text.contains("failed   done"), "{text}");
    assert_eq!(hub.refs.lock().unwrap()["done"], sha('e'));
}

#[test]
fn no_delete_without_a_log() {
    let (hub, home) = (hub(), Home::new("nolog"));
    let log = home.0.join("missing/log.jsonl");
    let (code, _) = go(
        &hub,
        &home,
        &["prune", "--apply", "--log", log.to_str().unwrap()],
    );
    assert!(matches!(code, Err(CoorError::Io(_))), "{code:?}");
    assert!(hub.has("done"));
    assert_eq!(hub.updates(), 0);
}

#[test]
fn the_patterns_of_the_option_and_of_the_file_protect() {
    let (hub, home) = (hub(), Home::new("protect"));
    let (_, text) = go(&hub, &home, &["prune", "--protect", "do*"]);
    assert!(text.contains("protected by 'do*'"), "{text}");
    std::fs::create_dir_all(&home.0).unwrap();
    let file = home.0.join("config.toml");
    std::fs::write(&file, "[repo_prune]\nprotect = [\"*ne\"]\n").unwrap();
    let (_, text) = go(&hub, &home, &["prune"]);
    assert!(text.contains("protected by '*ne'"), "{text}");
    for bad in ["protect = [\"\"]", "protects = [\"a\"]", "protect = \"a\""] {
        std::fs::write(&file, format!("[repo_prune]\n{bad}\n")).unwrap();
        let (code, _) = go(&hub, &home, &["prune"]);
        assert_eq!(code.unwrap_err().exit_code(), 2, "{bad}");
    }
}

#[test]
fn the_base_of_an_open_pr_in_the_fork_stays() {
    let (hub, home) = (hub(), Home::new("base"));
    hub.bases.lock().unwrap().push("done".into());
    let (_, text) = go(&hub, &home, &["prune", "--apply"]);
    assert!(text.contains("the base of an open PR"), "{text}");
    assert!(hub.has("done"));
}

/// Codex review of PR 544: 1,000 open PRs fill the list, and the PR with the
/// base `done` is not in it. The dry run must tell what `--apply` does.
#[test]
fn a_cut_list_of_open_prs_gives_the_same_dry_run_as_apply() {
    let (hub, home) = (hub(), Home::new("cutbases"));
    hub.bases
        .lock()
        .unwrap()
        .extend(vec!["work".to_string(); 1000]);
    hub.bases.lock().unwrap().push("done".into());
    let (code, text) = go(&hub, &home, &["prune"]);
    assert_eq!(code, Ok(0), "{text}");
    let keep = "keep     done aaaaaaaaaaaa the base of an open PR";
    assert!(text.contains(keep), "{text}");
    assert!(text.contains("0 to delete, 6 kept"), "{text}");
}

/// Codex review of PR 544: a log whose last line has no line end (an edit
/// by hand) must stay readable after the next delete.
#[test]
fn a_log_without_a_last_line_end_stays_readable() {
    let (hub, home) = (hub(), Home::new("noeol"));
    std::fs::create_dir_all(&home.0).unwrap();
    let old = json!({"at": "2026-11-01T00:00:00Z", "repo": FORK, "branch": "old",
        "tip": sha('e'), "reason": "the head of merged PR #8"});
    std::fs::write(home.0.join(LOG_FILE), old.to_string()).unwrap();
    let (code, text) = go(&hub, &home, &["prune", "--apply"]);
    assert_eq!(code, Ok(0), "{text}");
    assert!(!hub.has("done"));
    let (code, text) = go(&hub, &home, &["restore"]);
    assert_eq!(code, Ok(0), "{text}");
    assert!(text.contains("2 to restore"), "{text}");
}

#[test]
fn a_repository_that_is_not_a_fork_is_refused() {
    let hub = Hub {
        not_fork: true,
        ..hub()
    };
    let (code, _) = go(&hub, &Home::new("notfork"), &["prune", "--apply"]);
    let err = code.unwrap_err();
    assert!(err.to_string().contains("is not a fork"), "{err}");
    assert!(hub.has("done"));
}

#[test]
fn bad_command_lines_are_usage_errors() {
    for bad in [
        &["prune"][..],
        &["--fork", "a/b"],
        &["prune", "restore", "--fork", "a/b"],
        &["prune", "--fork", "a/b", "--fork", "c/d"],
        &["prune", "--fork", "a/b", "--closed-days", "-1"],
        &["prune", "--fork", "a/b", "--protect", ""],
        &["prune", "--fork", "a/b", "--branch", "x"],
        &["restore", "--fork", "a/b", "--closed-days", "3"],
        &["prune", "--fork", "a/b", "--apply=no"],
        &["prune", "--fork", "a/b", "--force"],
    ] {
        assert_eq!(parse(&words(bad)).unwrap_err().exit_code(), 2, "{bad:?}");
    }
    assert_eq!(parse(&[]), Ok(None));
    assert_eq!(parse(&words(&["prune", "--help"])), Ok(None));
}

#[test]
fn a_bad_log_or_a_bad_answer_is_a_clean_error() {
    let (hub, home) = (hub(), Home::new("bad"));
    let (code, _) = go(&hub, &home, &["restore"]);
    assert!(matches!(code, Err(CoorError::Io(_))));
    std::fs::create_dir_all(&home.0).unwrap();
    std::fs::write(home.0.join(LOG_FILE), "{\"branch\":\"x\"}\n").unwrap();
    let (code, _) = go(&hub, &home, &["restore"]);
    assert!(code.unwrap_err().to_string().contains("line 1"));
    for answer in ["", "[]", "{}", "{\"data\":{\"repository\":null}}"] {
        let gh = |args: &[String]| Ok(if args[0] == "pr" { "[]" } else { answer }.to_string());
        assert!(read_fork(FORK, &gh).is_err(), "{answer}");
        assert!(read_branch(FORK, "x", &gh).is_err(), "{answer}");
    }
}

/// The case of repo_option_tests.rs (#251) for `--fork`.
#[allow(clippy::type_complexity)]
pub(crate) fn repo_option_case() -> (
    &'static str,
    Box<dyn Fn(&dyn Fn(&str) -> Option<String>, &str) -> Result<(), CoorError>>,
) {
    let check = |_: &dyn Fn(&str) -> Option<String>, v: &str| {
        parse(&words(&["prune", "--fork", v])).map(|_| ())
    };
    ("repo_prune_args.rs", Box::new(check))
}
