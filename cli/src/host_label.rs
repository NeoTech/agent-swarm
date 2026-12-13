//! The opaque host label of NeoTech/agent-swarm#364 and #438: one label for each machine, also when each agent has its own COOR_HOME; a keyed hash (`ring::hmac`) of the machine id in the Linux file `/etc/machine-id`, the macOS tool `ioreg` or the Windows tool `reg`.

use std::path::Path;

use crate::error::CoorError;
use crate::host::{is_label, HostConfig};
use crate::preflight_checks::output;

/// The file that keeps the host label, when `[host] label` is not set.
pub const LABEL_FILE: &str = "host-label";
/// The key of the hash: the label is not the machine id and not a plain hash of it.
const LABEL_KEY: &[u8] = b"coor host label v1";

/// The label of this host. `[host] label` wins. Else the label comes from the machine id, so that
/// each agent of one machine has the same label (#438). Without a machine id it is the label in
/// `<home>/host-label`, a random one that is made on first use. `machine` reads the machine id.
pub fn host_label(
    home: &Path,
    config: &HostConfig,
    machine: impl FnOnce() -> Option<String>,
) -> Result<String, CoorError> {
    if let Some(label) = &config.label {
        return Ok(label.clone());
    }
    let path = home.join(LABEL_FILE);
    let kept = std::fs::read_to_string(&path);
    if let Some(id) = machine() {
        let label = machine_label(&id);
        // The file keeps the machine label, so that a later failed read of the machine id does
        // not change the label. It replaces the random label of an older coor.
        if !matches!(&kept, Ok(text) if text.trim() == label) {
            if let Err(err) = write_label(&path, &label) {
                eprintln!("coor: {err}; the host label {label} is used and not kept");
            }
        }
        return Ok(label);
    }
    match kept {
        Ok(text) if is_label(text.trim()) => return Ok(text.trim().to_owned()),
        Ok(_) => {
            return Err(CoorError::Config(format!(
                "{} does not hold an opaque label; delete it to make a new one",
                path.display()
            )))
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            return Err(CoorError::Io(format!(
                "cannot read {}: {err}",
                path.display()
            )))
        }
    }
    let mut bytes = [0u8; 4];
    getrandom::fill(&mut bytes)
        .map_err(|err| CoorError::Io(format!("no random source for the host label: {err}")))?;
    let label = label_of(&bytes);
    write_label(&path, &label)?;
    Ok(label)
}

/// The label that [`host_label`] gives, and where it comes from. It writes no file, so a check
/// can show it (`coor join`, #496). `None`: coor makes a random label at first use.
pub fn peek_label(
    home: &Path,
    config: &HostConfig,
    machine: impl FnOnce() -> Option<String>,
) -> Option<(String, &'static str)> {
    if let Some(label) = &config.label {
        return Some((label.clone(), "[host] label of config.toml"));
    }
    if let Some(id) = machine() {
        return Some((machine_label(&id), "the machine id"));
    }
    let kept = std::fs::read_to_string(home.join(LABEL_FILE)).ok()?;
    let kept = kept.trim();
    is_label(kept).then(|| (kept.to_string(), "the file host-label"))
}

fn write_label(path: &Path, label: &str) -> Result<(), CoorError> {
    std::fs::write(path, format!("{label}\n"))
        .map_err(|err| CoorError::Io(format!("cannot write {}: {err}", path.display())))
}

/// `h-` and 8 hex digits of the first 4 bytes.
fn label_of(bytes: &[u8]) -> String {
    let hex: String = bytes.iter().take(4).map(|b| format!("{b:02x}")).collect();
    format!("h-{hex}")
}

/// The label of a machine id: the id does not leave the host, only 32 bits of its keyed hash.
fn machine_label(id: &str) -> String {
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, LABEL_KEY);
    label_of(ring::hmac::sign(&key, id.as_bytes()).as_ref())
}

/// The id of this machine, or `None` when the system does not give a usable one.
pub fn machine_id() -> Option<String> {
    if cfg!(windows) {
        let key = r"HKLM\SOFTWARE\Microsoft\Cryptography";
        output("reg", &["query", key, "/v", "MachineGuid"]).and_then(|text| parse_reg(&text))
    } else if cfg!(target_os = "macos") {
        output("/usr/sbin/ioreg", &["-rd1", "-c", "IOPlatformExpertDevice"])
            .and_then(|text| parse_ioreg(&text))
    } else {
        std::fs::read_to_string("/etc/machine-id")
            .ok()
            .and_then(|text| usable_id(&text))
    }
}

/// 32 hex digits, with or without `-`, in lower case. An empty, a short and a blank id (one
/// repeated digit) are refused: many machines can have the same one.
fn usable_id(text: &str) -> Option<String> {
    let id: String = text
        .trim()
        .chars()
        .filter(|c| *c != '-')
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let first = id.chars().next()?;
    (id.len() == 32 && id.chars().all(|c| c.is_ascii_hexdigit()) && id.chars().any(|c| c != first))
        .then_some(id)
}

/// The line `"IOPlatformUUID" = "<id>"` of `ioreg`.
fn parse_ioreg(text: &str) -> Option<String> {
    text.lines()
        .find(|line| line.contains("\"IOPlatformUUID\""))
        .and_then(|line| line.split('"').nth(3))
        .and_then(usable_id)
}

/// The line `MachineGuid    REG_SZ    <id>` of `reg query`.
fn parse_reg(text: &str) -> Option<String> {
    text.lines()
        .find_map(|line| line.trim().strip_prefix("MachineGuid"))
        .and_then(|rest| rest.split_whitespace().last())
        .and_then(usable_id)
}

#[cfg(test)]
#[path = "host_label_tests.rs"]
mod tests;
