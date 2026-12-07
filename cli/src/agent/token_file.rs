//! The token of a credentials file for `coor agent init --token-file` (NeoTech/agent-swarm#378); reads the `token = "..."` file that `coor token issue --out` writes (docs/protocol.md, section 13).

use std::io::Read;
use std::path::Path;

use serde::Deserialize;

use crate::credentials::Token;
use crate::error::CoorError;
use crate::settings::Settings;

use super::broker::{checked_token, NewToken};

/// The longest permitted file, as for `credentials`.
const MAX_BYTES: u64 = 16 * 1024;

#[derive(Deserialize)]
struct File {
    token: Option<String>,
}

/// Read the token of a credentials file (`coor token issue --out`) and check
/// it with the broker, as `stdin_token` does.
pub(crate) fn file_token(settings: &Settings, path: &Path) -> Result<NewToken, CoorError> {
    checked_token(settings, read(path)?, "in the token file")
}

/// Read the `token` line of a credentials file. The file must be a regular
/// file that other users cannot read. No error text holds a part of the file.
pub(crate) fn read(path: &Path) -> Result<Token, CoorError> {
    let bad = |why: &str| CoorError::Usage(format!("--token-file {}: {why}", path.display()));
    let cannot = |err: std::io::Error| bad(&format!("cannot read it: {}", err.kind()));
    let file = std::fs::File::open(path).map_err(cannot)?;
    let meta = file.metadata().map_err(cannot)?;
    if !meta.is_file() {
        return Err(bad("it is not a regular file"));
    }
    crate::secret_permissions::check(path, &file, &meta)?;
    let mut text = String::new();
    file.take(MAX_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(cannot)?;
    if text.len() as u64 > MAX_BYTES {
        return Err(bad("it is too large"));
    }
    // The parser error can quote the file, so it is dropped here.
    let parsed: File = toml::from_str(&text).map_err(|_| bad("it is not a credentials file"))?;
    parsed
        .token
        .as_deref()
        .and_then(Token::new)
        .ok_or_else(|| bad("it needs the line token = \"...\" (visible ASCII, no space)"))
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn write(dir: &Path, name: &str, text: &str, mode: u32) -> std::path::PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, text).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        path
    }

    #[test]
    fn the_token_line_is_read_and_bad_files_are_refused_without_the_content() {
        let dir = std::env::temp_dir().join(format!("coor-token-file-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ok = write(&dir, "ok", "token = \"coor1.abc.def\"\n", 0o600);
        assert!(read(&ok).is_ok());
        for (name, text, mode) in [
            ("open", "token = \"coor1.secretvalue\"\n", 0o644),
            ("none", "other = \"x\"\n", 0o600),
            ("space", "token = \"a b secretvalue\"\n", 0o600),
            ("junk", "not toml secretvalue [\n", 0o600),
        ] {
            let path = write(&dir, name, text, mode);
            let err = read(&path).unwrap_err().to_string();
            assert!(!err.contains("secretvalue"), "{name}: {err}");
        }
        assert!(read(&dir.join("missing")).is_err());
        assert!(read(&dir).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
