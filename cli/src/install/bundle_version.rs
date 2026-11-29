//! The version of the Worker build that `coor install` uploads: read from `version.json` of the build folder (worker/scripts/version.mjs writes it) and compared with the version of this coor; rule "one version for the CLI and the Worker" of NeoTech/agent-swarm#23.

use std::io::{Read, Write};
use std::path::Path;

use serde::Deserialize;

use super::{say, version};
use crate::error::CoorError;

/// The file of the build folder with the version of the modules.
pub const VERSION_FILE: &str = "version.json";
/// The longest permitted version file.
const MAX_FILE_BYTES: u64 = 4096;

#[derive(Deserialize)]
struct VersionFile {
    version: Option<String>,
}

/// The version of the Worker build. `Ok(None)`: the folder has no
/// `version.json` (a build that is older than this rule).
pub fn read(dir: &Path) -> Result<Option<String>, CoorError> {
    let path = dir.join(VERSION_FILE);
    let invalid = || {
        CoorError::Config(format!(
            "{} is not valid: it must be {{\"version\": \"...\"}}. Build the Worker again with 'npm run build' in worker/",
            path.display()
        ))
    };
    let file = match std::fs::File::open(&path) {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => {
            return Err(CoorError::Config(format!(
                "cannot read {}: {}",
                path.display(),
                err.kind()
            )))
        }
    };
    let mut text = String::new();
    file.take(MAX_FILE_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|_| invalid())?;
    if text.len() as u64 > MAX_FILE_BYTES {
        return Err(invalid());
    }
    let parsed: VersionFile = serde_json::from_str(&text).map_err(|_| invalid())?;
    // A checked version has only A-Z a-z 0-9 . - +, so it is safe in a line.
    parsed
        .version
        .filter(|text| text.len() <= 128 && version::parse(text).is_some())
        .map(Some)
        .ok_or_else(invalid)
}

/// Compare the version of the Worker build with `ours`. A different version
/// is refused unless `force`: the Worker would record a version that its
/// modules do not have.
pub fn check(
    dir: &Path,
    ours: &str,
    force: bool,
    diag: &mut dyn Write,
) -> Result<Option<String>, CoorError> {
    let built = read(dir)?;
    match built.as_deref() {
        Some(version) if version == ours => {}
        Some(version) if force => say(
            diag,
            &format!("note: the Worker build has the version {version}, and this coor has the version {ours}; --force deploys it"),
        )?,
        Some(version) => return Err(CoorError::Config(format!(
            "the Worker build has the version {version}, and this coor has the version {ours}. Build the two from the same commit ('npm run build' in worker/ and 'cargo build -p coor'), or use --force"
        ))),
        None => say(
            diag,
            &format!(
                "note: {} has no {VERSION_FILE}; the version of the Worker modules is not compared with this coor",
                dir.display()
            ),
        )?,
    }
    Ok(built)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("coor-bundle-version-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_version_file_is_read_and_a_bad_file_is_refused() {
        let dir = temp_dir("read");
        assert_eq!(read(&dir).unwrap(), None);
        // The file can have CRLF line ends and other fields.
        std::fs::write(
            dir.join(VERSION_FILE),
            "{\"version\": \"0.1.0-dev.12+abc1234\", \"commit\": \"abc1234\"}\r\n",
        )
        .unwrap();
        assert_eq!(read(&dir).unwrap().as_deref(), Some("0.1.0-dev.12+abc1234"));
        for bad in [
            "",
            "[]",
            "{}",
            "{\"version\": 7}",
            "{\"version\": \"newest\"}",
            "{\"version\": \"0.1.0 \\u001b[31m\"}",
            "{\"version\": \"0.1.0\"",
        ] {
            std::fs::write(dir.join(VERSION_FILE), bad).unwrap();
            let err = read(&dir).unwrap_err();
            assert_eq!(err.exit_code(), 2, "{bad}");
            assert!(err.to_string().contains("npm run build"), "{err}");
        }
        std::fs::write(dir.join(VERSION_FILE), "x".repeat(5000)).unwrap();
        assert!(read(&dir).is_err());
    }

    #[test]
    fn a_different_build_version_is_refused_unless_forced() {
        let dir = temp_dir("check");
        let mut diag = Vec::new();
        check(&dir, "0.1.0-dev.3+aaaaaaa", false, &mut diag).unwrap();
        assert!(String::from_utf8_lossy(&diag).contains("has no version.json"));
        std::fs::write(
            dir.join(VERSION_FILE),
            "{\"version\": \"0.1.0-dev.3+aaaaaaa\"}\n",
        )
        .unwrap();
        let mut diag = Vec::new();
        check(&dir, "0.1.0-dev.3+aaaaaaa", false, &mut diag).unwrap();
        assert!(diag.is_empty(), "an equal version gives no note");
        // The same commit count with a different commit is a different build.
        let err = check(&dir, "0.1.0-dev.3+bbbbbbb", false, &mut diag).unwrap_err();
        assert_eq!(err.exit_code(), 2);
        let line = err.to_string();
        assert!(
            line.contains("0.1.0-dev.3+aaaaaaa") && line.contains("0.1.0-dev.3+bbbbbbb"),
            "{line}"
        );
        assert!(line.contains("--force"), "{line}");
        check(&dir, "0.1.0-dev.3+bbbbbbb", true, &mut diag).unwrap();
        assert!(String::from_utf8_lossy(&diag).contains("--force deploys it"));
    }
}
