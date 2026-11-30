//! Windows credential ACL tests for NeoTech/agent-swarm#49, using Win32 security descriptors.

use super::*;
use std::io::Write;
use std::path::PathBuf;

struct TempHome(PathBuf);

impl TempHome {
    fn new() -> Self {
        let mut random = [0; 8];
        getrandom::fill(&mut random).unwrap();
        let dir =
            std::env::temp_dir().join(format!("coor-acl-{:016x}", u64::from_ne_bytes(random)));
        std::fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn shared_credentials_are_refused_and_doctor_repairs_them() {
    let home = TempHome::new();
    let paths = crate::doctor::SECRET_FILES.map(|name| home.0.join(name));
    for path in &paths {
        open_new_private(path).unwrap();
        for trustee in ["WD", "BU", "AU"] {
            let shared = format!("D:P(A;;FA;;;OW)(A;;FR;;;{trustee})");
            set_dacl(&open_for_repair(path).unwrap(), &shared).unwrap();
            let file = File::open(path).unwrap();
            assert!(!descriptor(&file).unwrap().allows_private_read().unwrap());
            let meta = file.metadata().unwrap();
            let err = crate::secret_permissions::check(path, &file, &meta).unwrap_err();
            assert!(err.to_string().contains("--fix-permissions"));
        }
    }
    assert!(crate::credentials::load(&home.0)
        .unwrap_err()
        .to_string()
        .contains("--fix-permissions"));
    for path in &paths[1..] {
        assert!(
            crate::install::secret_file::read_private(path, &mut Vec::new())
                .unwrap_err()
                .to_string()
                .contains("--fix-permissions")
        );
    }
    let args = [
        "--fix-permissions".into(),
        "--home".into(),
        home.0.to_str().unwrap().into(),
    ];
    crate::doctor::run(&args, &|_| None, &mut Vec::new()).unwrap();
    for path in paths {
        let info = descriptor(&File::open(path).unwrap()).unwrap();
        assert!(info.owner_only().unwrap());
    }
}

#[test]
fn new_file_has_one_protected_owner_entry_even_in_a_shared_folder() {
    let home = TempHome::new();
    let folder = std::fs::OpenOptions::new()
        .access_mode(WRITE_DAC | READ_CONTROL)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(&home.0)
        .unwrap();
    set_dacl(&folder, "D:P(A;;FA;;;OW)(A;OIIO;FA;;;CO)(A;OIIO;FR;;;WD)").unwrap();
    let path = home.0.join("secret");
    let inherited = home.0.join("inherited");
    std::fs::File::create(&inherited).unwrap();
    assert!(!descriptor(&File::open(inherited).unwrap())
        .unwrap()
        .allows_private_read()
        .unwrap());
    let mut file = open_new_private(&path).unwrap();
    assert!(descriptor(&file).unwrap().owner_only().unwrap());
    file.write_all(b"test content").unwrap();
    drop(file);
    assert_eq!(std::fs::read(&path).unwrap(), b"test content");
    assert_eq!(
        open_new_private(&path).unwrap_err().kind(),
        std::io::ErrorKind::AlreadyExists
    );
}

#[test]
fn private_creation_supports_long_paths() {
    let home = TempHome::new();
    let dir = home.0.join("a".repeat(110)).join("b".repeat(110));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("credentials");
    open_new_private(&path).unwrap();
    assert!(descriptor(&File::open(path).unwrap())
        .unwrap()
        .owner_only()
        .unwrap());
}
