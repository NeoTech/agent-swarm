// NeoTech/agent-swarm#564: a log write of `coor repo prune` that really fails part way (a file size limit, POSIX `ulimit -f`), then `coor repo restore`; AGENTS.md permits unwrap, expect and panic in tests.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

/// A fake GitHub CLI: a branch exists while its file is in `refs`.
const GH: &str = r#"#!/bin/sh
here=$(dirname "$0")
node() {
  if [ -f "$here/refs/$1" ]; then
    printf '{"name":"%s","target":{"oid":"TIP"},"branchProtectionRule":null,"rules":{"totalCount":0},"associatedPullRequests":{"totalCount":1,"nodes":[{"number":1,"state":"MERGED","closedAt":"2026-11-01T00:00:00Z","headRefOid":"TIP","headRefName":"%s","headRepository":{"nameWithOwner":"fleet/tool"}}]}}' "$1" "$1"
  else
    printf null
  fi
}
repo='"id":"R_1","nameWithOwner":"fleet/tool","isFork":true,"defaultBranchRef":{"name":"main"}'
for arg in "$@"; do
  case "$arg" in
    ref=refs/heads/*) name=${arg#ref=refs/heads/} ;;
    after=*) after=${arg#after=} ;;
  esac
done
case "$*" in
  "pr list"*) echo '[]' ;;
  *query=mutation*)
    if [ "$after" = TIP ]; then : > "$here/refs/$name"; else rm "$here/refs/$name"; fi
    echo '{"data":{"updateRefs":{"clientMutationId":null}}}' ;;
  *qualifiedName*)
    echo "{\"data\":{\"repository\":{$repo,\"ref\":$(node "$name"),\"pullRequests\":{\"totalCount\":0}}}}" ;;
  *) echo "{\"data\":{\"repository\":{$repo,\"refs\":{\"nodes\":[$(node one),$(node two)]}}}}" ;;
esac
"#;

/// Run a program in a shell that sets a file size limit of one block. The
/// write that passes the limit is cut there, and the next one fails.
fn limited(dir: &Path, program: &str, args: &[&str]) -> std::io::Result<Output> {
    Command::new("sh")
        .args(["-c", "trap '' XFSZ; ulimit -f 1; exec \"$@\"", "sh"])
        .arg(program)
        .args(args)
        .current_dir(dir)
        .env("COOR_GH", dir.join("gh"))
        .output()
}

#[test]
fn restore_works_after_a_log_write_that_failed_part_way() {
    let dir = std::env::temp_dir().join(format!("coor-prune-cut-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("refs")).unwrap();
    let gh = dir.join("gh");
    let tip = "a".repeat(40);
    std::fs::write(&gh, GH.replace("TIP", &tip)).unwrap();
    std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
    for name in ["one", "two"] {
        std::fs::write(dir.join("refs").join(name), "").unwrap();
    }
    // The size of a block is 512 or 1024 bytes: it depends on the shell.
    let probe = ["if=/dev/zero", "of=probe", "bs=4096", "count=1"];
    limited(&dir, "dd", &probe).unwrap();
    let limit = std::fs::metadata(dir.join("probe")).unwrap().len();
    // An old entry leaves space for one entry and a part of the second.
    let old = |pad: usize| {
        let reason = "x".repeat(pad);
        let entry = serde_json::json!({"at": "", "repo": "other/repo", "branch": "old",
            "tip": tip, "reason": reason});
        format!("{entry}\n")
    };
    let pad = usize::try_from(limit).unwrap() - 230 - old(0).len();
    let log = dir.join("log.jsonl");
    std::fs::write(&log, old(pad)).unwrap();

    let coor = env!("CARGO_BIN_EXE_coor");
    let args = |verb| {
        [
            ["repo", verb, "--apply"],
            ["--fork", "fleet/tool", "--home"],
            [".", "--log", "log.jsonl"],
        ]
        .concat()
    };
    let pruned = limited(&dir, coor, &args("prune")).unwrap();
    let text = format!("{pruned:?}");
    assert_eq!(pruned.status.code(), Some(1), "{text}");
    assert!(text.contains("cannot write log.jsonl"), "{text}");
    assert!(!dir.join("refs/one").exists(), "the first delete worked");
    assert!(dir.join("refs/two").exists(), "no delete without its entry");
    let cut = std::fs::read_to_string(&log).unwrap();
    assert!(!cut.ends_with('\n') && cut.lines().count() == 3, "{cut}");

    let restored = Command::new(coor)
        .args(args("restore"))
        .current_dir(&dir)
        .env("COOR_GH", &gh)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&restored.stdout);
    assert_eq!(restored.status.code(), Some(0), "{restored:?}");
    assert!(text.contains("note: line 3 of the log is cut"), "{text}");
    assert!(text.contains("1 restored, 0 exist, 0 failed"), "{text}");
    assert!(dir.join("refs/one").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}
