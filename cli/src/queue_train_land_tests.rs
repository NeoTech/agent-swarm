//! Tests of the `land` and `done` train steps (NeoTech/agent-swarm#349): fake tools, and a real temporary git repository.

use super::*;
use std::cell::RefCell;
use std::path::Path;
use std::process::Command;

const LEASE: &str = "abcdefghijklmnop";
fn sha(c: char) -> String {
    c.to_string().repeat(40)
}
fn view(id: u64, state: &str) -> Value {
    json!({"id": id, "base": "main", "state": state, "lease_id": LEASE, "agent": "merger",
        "members": [{"pr": 5, "head": sha('a')}, {"pr": 6, "head": sha('b')}]})
}

/// A fake world: scripted outputs of each program call, and each broker request.
struct Fake {
    calls: RefCell<Vec<String>>,
    posts: RefCell<Vec<Value>>,
    sleeps: RefCell<usize>,
}
impl Fake {
    fn new() -> Fake {
        Fake {
            calls: RefCell::new(vec![]),
            posts: RefCell::new(vec![]),
            sleeps: RefCell::new(0),
        }
    }
}
fn land_body(head: &str) -> Map<String, Value> {
    let v = json!({"op": "train_land", "kind": "merge", "base": "main", "train": 3,
        "lease_id": LEASE, "pr": 5, "head": head});
    v.as_object().cloned().unwrap()
}
fn list_answer(base_head: &str) -> Value {
    let mut t = view(3, "landing");
    t["base_head"] = json!(base_head);
    json!({"entries": [], "trains": [t]})
}

#[test]
fn land_stops_the_train_when_the_merge_commit_stays_unknown() {
    let fake = Fake::new();
    let run = |program: &str, args: &[String]| {
        fake.calls
            .borrow_mut()
            .push(format!("{program} {}", args.join(" ")));
        Ok(r#"{"mergeCommit":null}"#.to_string())
    };
    let sleep = |_: Duration| *fake.sleeps.borrow_mut() += 1;
    let post = |b: &Value| {
        fake.posts.borrow_mut().push(b.clone());
        Ok(if b["op"] == "list" {
            list_answer(&sha('b'))
        } else {
            json!({})
        })
    };
    let tools = Tools {
        run: &run,
        sleep: &sleep,
        post: &post,
        gh: "gh",
    };
    let err = land(&land_body(&sha('a')), Some("example/repo"), &tools).unwrap_err();
    assert!(
        err.to_string().contains("merge commit unknown: #5"),
        "{err}"
    );
    let calls = fake.calls.borrow();
    assert_eq!(calls.len(), MERGE_COMMIT_TRIES, "{calls:?}");
    assert_eq!(
        calls[0],
        "gh pr view 5 --json mergeCommit --repo example/repo"
    );
    assert_eq!(
        *fake.sleeps.borrow(),
        MERGE_COMMIT_TRIES - 1,
        "no wait after the last try"
    );
    let posts = fake.posts.borrow();
    assert_eq!(
        posts.last().unwrap(),
        &json!({"op": "train_stop", "kind": "merge", "base": "main", "train": 3,
            "reason": "merge commit unknown: #5", "lease_id": LEASE})
    );
    assert!(
        !posts.iter().any(|p| p["op"] == "train_land"),
        "no land without a merge commit"
    );
}

fn git(dir: &Path, list: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(list)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {list:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// A scratch directory that is removed at the end of the test.
struct TempDir(std::path::PathBuf);
impl TempDir {
    fn new() -> TempDir {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!("coor-train-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        TempDir(path)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A repository with `main` at `base`, a PR commit `head`, and the merge commit of the PR.
fn repo() -> (TempDir, String, String, String) {
    let dir = TempDir::new();
    let d = dir.path();
    git(d, &["init", "--quiet", "-b", "main"]);
    std::fs::write(d.join("a"), "1").unwrap();
    git(d, &["add", "a"]);
    git(d, &["commit", "--quiet", "-m", "base"]);
    let base = git(d, &["rev-parse", "HEAD"]);
    git(d, &["checkout", "--quiet", "-b", "pr"]);
    std::fs::write(d.join("b"), "2").unwrap();
    git(d, &["add", "b"]);
    git(d, &["commit", "--quiet", "-m", "pr"]);
    let head = git(d, &["rev-parse", "HEAD"]);
    git(d, &["checkout", "--quiet", "main"]);
    git(d, &["merge", "--quiet", "--no-ff", "--no-edit", "pr"]);
    let merge = git(d, &["rev-parse", "HEAD"]);
    (dir, base, head, merge)
}

/// `land` against a real git repository; `git fetch` is a no-op here (there is no origin).
fn land_in(dir: &Path, base_head: &str, head: &str, merge: &str) -> Value {
    let posts = RefCell::new(Vec::new());
    let run = |program: &str, args: &[String]| -> Result<String, CoorError> {
        if program == "gh" {
            return Ok(json!({"mergeCommit": {"oid": merge}}).to_string());
        }
        if args.first().map(String::as_str) == Some("fetch") {
            return Ok(String::new());
        }
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .unwrap();
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).to_string())
        } else {
            Err(CoorError::Transport("git failed".into()))
        }
    };
    let post = |b: &Value| {
        posts.borrow_mut().push(b.clone());
        Ok(if b["op"] == "list" {
            list_answer(base_head)
        } else {
            b.clone()
        })
    };
    let tools = Tools {
        run: &run,
        sleep: &|_| {},
        post: &post,
        gh: "gh",
    };
    land(&land_body(head), None, &tools).unwrap()
}

#[test]
fn land_reports_base_moved_when_a_hand_commit_is_the_first_parent() {
    let (dir, base, head, merge) = repo();
    let sent = land_in(dir.path(), &base, &head, &merge);
    assert_eq!(sent["op"], json!("train_land"));
    assert_eq!(sent["main_head"], json!(merge));
    assert!(
        sent.get("base_moved").is_none(),
        "the first parent is the train base"
    );
    // A hand commit on main between two landings: the next merge has it as first parent.
    let d = dir.path();
    std::fs::write(d.join("c"), "3").unwrap();
    git(d, &["add", "c"]);
    git(d, &["commit", "--quiet", "-m", "hand"]);
    git(d, &["checkout", "--quiet", "-b", "pr2", &merge]);
    std::fs::write(d.join("e"), "4").unwrap();
    git(d, &["add", "e"]);
    git(d, &["commit", "--quiet", "-m", "pr2"]);
    let head2 = git(d, &["rev-parse", "HEAD"]);
    git(d, &["checkout", "--quiet", "main"]);
    git(d, &["merge", "--quiet", "--no-ff", "--no-edit", "pr2"]);
    let merge2 = git(d, &["rev-parse", "HEAD"]);
    // The stored train base is the first landing; the real first parent is the hand commit.
    let sent = land_in(d, &merge, &head2, &merge2);
    assert_eq!(sent["base_moved"], json!(true));
    assert_eq!(sent["main_head"], json!(merge2));
}

#[test]
fn done_compares_the_landed_and_the_tested_tree() {
    let (dir, _base, head, merge) = repo();
    let d = dir.path().to_path_buf();
    let run = move |_: &str, args: &[String]| -> Result<String, CoorError> {
        let out = Command::new("git")
            .arg("-C")
            .arg(&d)
            .args(args)
            .output()
            .unwrap();
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    };
    let post = |b: &Value| Ok(b.clone());
    let tools = Tools {
        run: &run,
        sleep: &|_| {},
        post: &post,
        gh: "gh",
    };
    let body = json!({"op": "train_done", "kind": "merge", "base": "main", "train": 3,
        "lease_id": LEASE, "main_head": merge});
    let body = body.as_object().cloned().unwrap();
    // The merge of main + PR has the tree of the PR head here (the PR is on top of main).
    assert_eq!(
        done(&body, &head, &tools).unwrap()["tree_match"],
        json!(true)
    );
    let base = git(dir.path(), &["rev-parse", "HEAD~1"]);
    assert_eq!(
        done(&body, &base, &tools).unwrap()["tree_match"],
        json!(false)
    );
}
