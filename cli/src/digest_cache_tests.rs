//! Tests of the disk cache of `coor digest` (NeoTech/agent-swarm#634): broken files, file modes, the folder of each system and the limits of size and age.

use super::*;
use crate::release::TempDir;

fn open(dir: &Path, scope: &str) -> Store {
    let path = dir.to_string_lossy().into_owned();
    Store::open(&move |key| (key == ENV_CACHE).then(|| path.clone()), scope)
}

#[test]
fn a_broken_file_is_not_an_answer() {
    let dir = TempDir::new().unwrap();
    let store = open(&dir.path, "a");
    assert_eq!(store.get("x"), None);
    let text = "one\ntwo \u{e4}\n";
    store.put("x", text);
    assert_eq!(store.get("x").as_deref(), Some(text));
    let file = dir.path.join("digest").join(name_of("a")).join("x");
    let good = std::fs::read(&file).unwrap();
    for broken in [&good[..good.len() - 1], &good[3..], b"", b"\xff\n"] {
        std::fs::write(&file, broken).unwrap();
        assert_eq!(store.get("x"), None);
    }
    store.put("x", text);
    assert_eq!(store.get("x").as_deref(), Some(text));
    assert_eq!(open(&dir.path, "b").get("x"), None, "a different scope");
}

#[cfg(unix)]
#[test]
fn only_the_user_can_read_the_files() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new().unwrap();
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let top = dir.path.join("digest");
    std::fs::create_dir(&top).unwrap();
    std::fs::set_permissions(&top, std::fs::Permissions::from_mode(0o755)).unwrap();
    let store = open(&dir.path, "a");
    store.put("x", "text");
    let folder = top.join(name_of("a"));
    assert_eq!((mode(&top), mode(&folder)), (0o700, 0o700));
    assert_eq!(mode(&folder.join("x")), 0o600);
}

#[test]
fn a_folder_that_cannot_be_made_is_no_error() {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path.join("digest"), "a file").unwrap();
    let store = open(&dir.path, "a");
    store.put("x", "text");
    store.prune();
    assert_eq!(store.get("x"), None);
}

#[test]
fn a_path_that_is_not_absolute_is_not_used() {
    let env = |key: &str| (key == ENV_CACHE).then(|| "cache".to_string());
    assert_eq!(root(&env), None);
    if cfg!(all(unix, not(target_os = "macos"))) {
        let home = |key: &str| (key == "HOME").then(|| "/h".to_string());
        assert_eq!(root(&home), Some(PathBuf::from("/h/.cache/coor")));
    }
}

#[test]
fn old_files_go_and_the_newest_stay_in_the_size_limit() {
    let dir = TempDir::new().unwrap();
    let store = open(&dir.path, "a");
    let folder = dir.path.join("digest").join(name_of("a"));
    let hours = |name: &str, hours: u64| {
        let file = std::fs::File::options()
            .append(true)
            .open(folder.join(name))
            .unwrap();
        let time = SystemTime::now() - Duration::from_secs(hours * 3600);
        file.set_modified(time).unwrap();
    };
    for name in ["new", "day", "week", "month", "tmp-1", "tmp-2"] {
        store.put(name, &"x".repeat(1000));
    }
    hours("day", 24);
    hours("week", 7 * 24);
    hours("month", 30 * 24);
    hours("tmp-1", 2);
    store.prune();
    let names = || {
        let mut names: Vec<String> = entries(&folder)
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    };
    assert_eq!(names(), ["day", "new", "tmp-2", "week"]);
    // The next cleanup is an hour later.
    hours("new", 30 * 24);
    store.prune();
    assert_eq!(names().len(), 4);
    prune_to(&dir.path.join("digest"), 2500);
    assert_eq!(names(), ["day", "tmp-2"]);
}
