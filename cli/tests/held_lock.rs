//! The lock helper of the CLI tests (#223): an explicit release ends an advisory lock (`std::fs::File::unlock`) also while a copy of the descriptor is open.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::run::hold_lock;

fn lock_path(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("coor-held-lock-{}", common::unique()));
    std::fs::create_dir(&dir).unwrap();
    dir.join(name)
}

fn free(path: &std::path::Path) -> bool {
    let other = std::fs::File::options().write(true).open(path).unwrap();
    let got = other.try_lock().is_ok();
    if got {
        other.unlock().unwrap();
    }
    got
}

// A process that another test thread starts gets a copy of each open
// descriptor until its exec. `try_clone` makes the same copy. On Windows a
// child gets no copy (the standard library makes handles that a child does
// not inherit), so this rule is for Unix (flock) only.
#[cfg(unix)]
#[test]
fn a_plain_close_leaves_the_lock_with_a_copy_of_the_descriptor() {
    // The old pattern of the tests: try_lock, then drop. It is the cause of #223.
    let path = lock_path("plain.lock");
    let file = std::fs::File::create(&path).unwrap();
    file.try_lock().unwrap();
    let copy = file.try_clone().unwrap();
    drop(file);
    assert!(!free(&path), "the copy keeps the lock after the close");
    drop(copy);
    assert!(free(&path));
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
}

#[test]
fn release_ends_the_lock_while_a_copy_of_the_descriptor_is_open() {
    let path = lock_path("held.lock");
    let lock = hold_lock(&path);
    assert!(!free(&path));
    let copy = lock.copy();
    lock.release();
    assert!(free(&path), "the release ends the lock at once");
    drop(copy);
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
}

#[test]
fn a_dropped_hold_also_ends_the_lock() {
    let path = lock_path("dropped.lock");
    let lock = hold_lock(&path);
    let copy = lock.copy();
    drop(lock);
    assert!(free(&path));
    drop(copy);
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
}
