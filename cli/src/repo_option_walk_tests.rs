//! The file walk of the repository option tests (NeoTech/agent-swarm#251): each source file that parses a repository value has a case in `cases()` of repo_option_tests.rs; std::fs only.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::cases;

/// The table above names each source file that parses a repository value:
/// a file with `<owner/repo>` in its usage text, an option arm `"repo" =>`,
/// `"channel" =>` or `"--channel" =>`, or a caller of `settings_option` (the
/// `--channel` option). A new command must join it.
#[test]
fn the_walk_covers_each_file_with_a_repo_option() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let covered: Vec<&str> = cases().iter().map(|(file, _)| *file).collect();
    let mut missing = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let file = path
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            let test_file = file.ends_with("_tests.rs")
                || file == "tests.rs"
                || file.ends_with("/tests.rs")
                || file.contains("/tests/");
            if !file.ends_with(".rs") || test_file {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let code = text.split("\nmod tests {").next().unwrap_or("");
            let option_arm = ["\"repo\" =>", "\"channel\" =>", "\"--channel\" =>"]
                .iter()
                .any(|arm| code.contains(arm));
            // channel.rs holds the rule; args.rs defines `settings_option`.
            let takes_repo = file != "channel.rs"
                && (code.contains("<owner/repo>")
                    || option_arm
                    || (code.contains("settings_option(") && file != "args.rs"));
            if takes_repo && !covered.contains(&file.as_str()) {
                missing.push(file);
            }
        }
    }
    missing.sort();
    assert!(
        missing.is_empty(),
        "add these files to cases(): {missing:?}"
    );
}

/// Values that `Channel::parse` refuses: the first two hold a token form; the last passed the old check of `queue merge audit`.
pub(super) fn refused_values() -> Vec<String> {
    let coor = format!("coor1.{}.{}", "0123456789abcdef", "A".repeat(43));
    let github = format!("gho_{}", "a1".repeat(18));
    vec![
        format!("o/{coor}"),
        format!("o/{github}"),
        format!("o/x-{github}"),
        "o_x/r".to_string(),
    ]
}
