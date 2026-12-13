//! Tests of the host label (NeoTech/agent-swarm#364, #438): invented machine ids and scratch folders only.

use std::path::PathBuf;

use super::*;

const ID: &str = "0123456789abcdef0123456789abcdef";

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("coor-label-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn none() -> Option<String> {
    None
}

fn id() -> Option<String> {
    Some(ID.to_owned())
}

fn set(label: &str) -> HostConfig {
    HostConfig {
        label: Some(label.into()),
        ..HostConfig::default()
    }
}

#[test]
fn without_a_machine_id_the_label_is_random_and_stays() {
    let home = scratch("random");
    let config = HostConfig::default();
    let first = host_label(&home, &config, none).unwrap();
    assert!(
        is_label(&first) && first.starts_with("h-") && first.len() == 10,
        "{first}"
    );
    assert_eq!(host_label(&home, &config, none).unwrap(), first);
    assert_eq!(host_label(&home, &set("lab-7"), none).unwrap(), "lab-7");
    // A file that does not hold a label is an error, not a label.
    std::fs::write(home.join(LABEL_FILE), "box.example.com\n").unwrap();
    assert!(host_label(&home, &config, none).is_err());
    let _ = std::fs::remove_dir_all(&home);
}

/// Issue #438: each agent has its own COOR_HOME, and the console shows one card for each machine.
#[test]
fn two_homes_of_one_machine_have_the_same_label() {
    let (one, two) = (scratch("one"), scratch("two"));
    let config = HostConfig::default();
    // The second home has the random label of an older coor: the machine label replaces it.
    std::fs::write(two.join(LABEL_FILE), "h-0a1b2c3d\n").unwrap();
    let label = host_label(&one, &config, id).unwrap();
    assert!(is_label(&label) && label.len() == 10, "{label}");
    assert_eq!(host_label(&two, &config, id).unwrap(), label);
    // A later failed read of the machine id keeps the label.
    assert_eq!(host_label(&two, &config, none).unwrap(), label);
    // A different machine has a different label, also with a copied home.
    let other = || Some(ID.replace('0', "f"));
    assert_ne!(host_label(&two, &config, other).unwrap(), label);
    // The setting wins, and then the machine id is not read.
    let unread = || panic!("the machine id is read");
    assert_eq!(host_label(&one, &set("lab-7"), unread).unwrap(), "lab-7");
    for home in [one, two] {
        let _ = std::fs::remove_dir_all(&home);
    }
}

#[test]
fn a_home_that_cannot_keep_the_label_still_gives_it() {
    let home = scratch("gone");
    std::fs::remove_dir_all(&home).unwrap();
    let label = host_label(&home, &HostConfig::default(), id).unwrap();
    assert_eq!(label, machine_label(ID));
}

#[test]
fn the_label_does_not_show_the_machine_id() {
    let label = machine_label(ID);
    let hex = label.strip_prefix("h-").unwrap();
    assert!(!ID.contains(hex), "{label}");
    // Not a plain SHA-256 of the id: a list of known ids does not give the labels.
    let plain = ring::digest::digest(&ring::digest::SHA256, ID.as_bytes());
    assert_ne!(label, label_of(plain.as_ref()));
}

#[test]
fn each_system_gives_the_id_in_one_form() {
    let ioreg = "+-o J000AP  <class IOPlatformExpertDevice>\n    {\n      \"IOPlatformSerialNumber\" = \"X0\"\n      \"IOPlatformUUID\" = \"01234567-89AB-CDEF-0123-456789ABCDEF\"\n    }\n";
    assert_eq!(parse_ioreg(ioreg).as_deref(), Some(ID));
    assert_eq!(parse_ioreg("\"IOPlatformSerialNumber\" = \"X0\"\n"), None);
    let reg = "\r\nHKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Cryptography\r\n    MachineGuid    REG_SZ    01234567-89ab-cdef-0123-456789abcdef\r\n\r\n";
    assert_eq!(parse_reg(reg).as_deref(), Some(ID));
    assert_eq!(
        parse_reg("ERROR: The system was unable to find the key.\r\n"),
        None
    );
    assert_eq!(usable_id(&format!("{ID}\n")).as_deref(), Some(ID));
    for bad in ["", "\n", "uninitialized\n", "0123", &"0".repeat(32)] {
        assert_eq!(usable_id(bad), None, "{bad:?}");
    }
}

/// #496: the check of `coor join` shows the label and its source, and writes no file.
#[test]
fn a_peek_shows_the_label_and_writes_nothing() {
    let home = scratch("peek");
    assert_eq!(
        peek_label(&home, &set("lab-1"), id),
        Some(("lab-1".into(), "[host] label of config.toml"))
    );
    let (label, from) = peek_label(&home, &HostConfig::default(), id).unwrap();
    assert_eq!(
        (label.as_str(), from),
        (machine_label(ID).as_str(), "the machine id")
    );
    assert_eq!(peek_label(&home, &HostConfig::default(), none), None);
    assert!(!home.join(LABEL_FILE).exists());
    std::fs::write(home.join(LABEL_FILE), "h-0000abcd\n").unwrap();
    assert_eq!(
        peek_label(&home, &HostConfig::default(), none),
        Some(("h-0000abcd".into(), "the file host-label"))
    );
    std::fs::remove_dir_all(home).unwrap();
}
