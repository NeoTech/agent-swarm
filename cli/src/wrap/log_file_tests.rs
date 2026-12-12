//! Tests of the private open of the `coor wrap` log (log_file.rs, NeoTech/agent-swarm#452); the modes and flags are from POSIX.1-2017 open() and mkdir().
use super::*;

/// A new empty folder for one test; it does not exist yet.
fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("coor-452-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};

    fn mode(path: &Path) -> u32 {
        std::fs::symlink_metadata(path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777
    }

    fn set_mode(path: &Path, mode: u32) {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    fn refusal(path: &Path) -> String {
        match open(path) {
            Ok(_) => panic!("{} must be refused", path.display()),
            Err(err) => err.to_string(),
        }
    }

    #[test]
    fn a_new_folder_has_mode_0700_and_a_new_log_has_mode_0600() {
        let root = scratch("new");
        // Two missing levels: each folder that open() makes is private.
        let log = root.join("wrap").join("monitor.log");
        open(&log).unwrap();
        assert_eq!(mode(&root), 0o700);
        assert_eq!(mode(&root.join("wrap")), 0o700);
        assert_eq!(mode(&log), 0o600);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn an_old_wide_folder_and_log_get_private_modes_and_keep_their_lines() {
        let dir = scratch("wide");
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("monitor.log");
        std::fs::write(&log, "old line\n").unwrap();
        set_mode(&dir, 0o755);
        set_mode(&log, 0o644);
        let mut file = open(&log).unwrap();
        std::io::Write::write_all(&mut file, b"new line\n").unwrap();
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&log), 0o600);
        assert_eq!(std::fs::read(&log).unwrap(), b"old line\nnew line\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_symbolic_link_at_the_log_path_is_refused_and_its_target_is_not_changed() {
        let dir = scratch("link");
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("other");
        std::fs::write(&target, "keep\n").unwrap();
        set_mode(&target, 0o644);
        let log = dir.join("monitor.log");
        symlink(&target, &log).unwrap();
        assert!(refusal(&log).contains("is a symbolic link"));
        assert_eq!(std::fs::read(&target).unwrap(), b"keep\n");
        assert_eq!(mode(&target), 0o644);
        // A link to a file that does not exist does not make that file.
        let missing = dir.join("missing");
        let dangling = dir.join("dangling.log");
        symlink(&missing, &dangling).unwrap();
        assert!(refusal(&dangling).contains("is a symbolic link"));
        assert!(std::fs::symlink_metadata(&missing).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_symbolic_link_at_the_log_folder_is_refused() {
        let root = scratch("dirlink");
        let real = root.join("real");
        std::fs::create_dir_all(&real).unwrap();
        symlink(&real, root.join("wrap")).unwrap();
        let text = refusal(&root.join("wrap").join("monitor.log"));
        assert!(text.contains("is a symbolic link"), "{text}");
        assert!(std::fs::read_dir(&real).unwrap().next().is_none());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_log_path_that_is_not_a_regular_file_is_refused() {
        let dir = scratch("kind");
        std::fs::create_dir_all(dir.join("folder.log")).unwrap();
        assert!(open(&dir.join("folder.log")).is_err());
        // A FIFO with no reader gives an error, not a hang (O_NONBLOCK).
        let fifo = dir.join("fifo.log");
        let made = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap();
        assert!(made.success());
        assert!(refusal(&fifo).contains("is not a regular file"));
        // A folder at the place of the log folder.
        std::fs::write(dir.join("file"), "").unwrap();
        assert!(refusal(&dir.join("file").join("monitor.log")).contains("is not a folder"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_folder_or_log_of_another_user_is_refused() {
        let dir = scratch("owner");
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("monitor.log");
        std::fs::write(&log, "").unwrap();
        let meta = std::fs::metadata(&log).unwrap();
        assert!(imp::check(&log, &meta, meta.uid()).is_ok());
        let other = imp::check(&log, &meta, meta.uid().wrapping_add(1)).unwrap_err();
        assert_eq!(other.kind(), std::io::ErrorKind::PermissionDenied);
        assert!(other.to_string().contains("is owned by another user"));
        // The real check uses the user of this process.
        assert_eq!(imp::me(), meta.uid());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn the_log_is_opened_for_append_on_each_system() {
    let dir = scratch("append");
    let log = dir.join("wrap").join("monitor.log");
    std::io::Write::write_all(&mut open(&log).unwrap(), b"one\n").unwrap();
    std::io::Write::write_all(&mut open(&log).unwrap(), b"two\n").unwrap();
    assert_eq!(std::fs::read(&log).unwrap(), b"one\ntwo\n");
    std::fs::remove_dir_all(&dir).unwrap();
}
