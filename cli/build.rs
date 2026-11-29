//! Build step of the coor CLI: writes the rolling version of NeoTech/agent-swarm#23 (`<manifest version>-dev.<N>+<commit>`) into the build as COOR_VERSION and COOR_COMMIT. worker/scripts/version.mjs has the same rule for the Worker. Cargo build scripts: https://doc.rust-lang.org/cargo/reference/build-scripts.html.

use std::path::Path;
use std::process::Command;

/// The text for a build with no git data (a source archive).
const UNKNOWN: &str = "unknown";
/// The length of the commit text in the version.
const COMMIT_CHARS: usize = 7;

/// Run git in the package folder. `None`: no git, no repository or an error.
fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!text.is_empty()).then_some(text)
}

/// The rule (the same as in worker/scripts/version.mjs):
/// - HEAD has the tag `v<base>`: the version is `<base>`.
/// - If not: `<base>-dev.<N>+<commit>`. `<N>` is the number of commits
///   after the last tag `v<number>...`, or of all commits when there is no
///   such tag. `<commit>` is the first 7 characters of the commit id.
/// - No git data: `<base>-dev.0+unknown`.
fn rolling_version(dir: &Path, base: &str) -> (String, String) {
    let head = git(dir, &["rev-parse", "--verify", "HEAD"])
        .filter(|id| id.len() >= COMMIT_CHARS && id.bytes().all(|b| b.is_ascii_hexdigit()));
    let Some(head) = head else {
        return (format!("{base}-dev.0+{UNKNOWN}"), UNKNOWN.to_string());
    };
    let commit: String = head.chars().take(COMMIT_CHARS).collect();
    let release_tag = format!("v{base}");
    let exact = git(
        dir,
        &[
            "describe",
            "--tags",
            "--exact-match",
            "--match",
            &release_tag,
            "HEAD",
        ],
    );
    if exact.as_deref() == Some(release_tag.as_str()) {
        return (base.to_string(), commit);
    }
    let last_tag = git(
        dir,
        &[
            "describe",
            "--tags",
            "--abbrev=0",
            "--match",
            "v[0-9]*",
            "HEAD",
        ],
    );
    let range = match &last_tag {
        Some(tag) => format!("{tag}..HEAD"),
        None => "HEAD".to_string(),
    };
    let count = git(dir, &["rev-list", "--count", &range])
        .filter(|n| n.len() <= 9 && n.bytes().all(|b| b.is_ascii_digit()))
        .unwrap_or_else(|| "0".to_string());
    (format!("{base}-dev.{count}+{commit}"), commit)
}

fn main() {
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| ".".to_string());
    let dir = Path::new(&dir);
    let base = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".to_string());
    let (version, commit) = rolling_version(dir, &base);
    println!("cargo:rustc-env=COOR_VERSION={version}");
    println!("cargo:rustc-env=COOR_COMMIT={commit}");
    println!("cargo:rerun-if-changed=build.rs");
    // A new commit, a checkout or a new tag changes one of these paths.
    for path in ["HEAD", "logs/HEAD", "packed-refs", "refs/tags"] {
        // A path that does not exist would start this step at each build.
        let found = git(dir, &["rev-parse", "--git-path", path]).map(|found| dir.join(found));
        if let Some(found) = found.filter(|found| found.exists()) {
            println!("cargo:rerun-if-changed={}", found.display());
        }
    }
}
