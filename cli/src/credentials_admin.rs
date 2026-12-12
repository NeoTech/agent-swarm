//! The credential of an admin command, and the error that names an admin folder when there is none; behaviour from NeoTech/agent-swarm#426, folders from docs/admin-guide.md ("Install the broker").

use std::path::{Path, PathBuf};

use super::{agent_token, invalid, read, CredentialsFile, Token, CREDENTIALS_FILE};
use crate::channel::Channel;
use crate::error::CoorError;
use crate::install::admin::ADMIN_FILE;

/// The most admin folders that one error names.
const MAX_FOLDERS: usize = 3;

/// Read the broker admin secret or the token for the selected channel.
pub fn load_admin(home: &Path, channel: &Channel) -> Result<Token, CoorError> {
    let no_file = std::fs::metadata(home.join(CREDENTIALS_FILE))
        .is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound);
    if no_file {
        return Err(no_admin(home, channel));
    }
    let (path, parsed) = read(home)?;
    match parsed.admin_secret.as_deref() {
        Some(secret) => Token::new(secret).ok_or_else(|| invalid(&path, "admin_secret")),
        None if has_token(&parsed, channel) => agent_token(&path, &parsed, channel),
        None => Err(no_admin(home, channel)),
    }
}

/// True when the file has a token for the channel. A channel key that is not
/// valid counts too: `agent_token` then gives the error that names it.
fn has_token(file: &CredentialsFile, channel: &Channel) -> bool {
    file.token.is_some()
        || file
            .tokens
            .keys()
            .any(|name| !matches!(Channel::parse(name), Ok(other) if other.key() != channel.key()))
}

/// The names of the folders directly below `home` that can hold an admin
/// credential. A folder with an `admin_secret` is a sure one. The file does
/// not show the role of a token, so a folder with only a token counts when
/// "admin" is in its name. The sure folders come first.
fn admin_folders(home: &Path, channel: &Channel) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(home) else {
        return Vec::new();
    };
    let mut found: Vec<(bool, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let dir = entry.path();
            // `read` opens the file, and the open of a pipe can wait for ever.
            if !dir.join(CREDENTIALS_FILE).is_file() {
                return None;
            }
            // A file that is not private or not valid does not work: skip it.
            let (path, file) = read(&dir).ok()?;
            let sure = file.admin_secret.as_deref().and_then(Token::new).is_some();
            let name = PathBuf::from(entry.file_name());
            let named = name
                .to_string_lossy()
                .to_ascii_lowercase()
                .contains("admin");
            (sure || (named && agent_token(&path, &file, channel).is_ok())).then_some((!sure, name))
        })
        .collect();
    found.sort();
    found.truncate(MAX_FOLDERS);
    found.into_iter().map(|(_, name)| name).collect()
}

/// The error for a settings folder with no credential for an admin command.
/// It has folder names only, never a part of a credentials file. An error
/// line is cut at 300 characters, so the next step comes before the roles.
fn no_admin(home: &Path, channel: &Channel) -> CoorError {
    let folders = admin_folders(home, channel);
    let next = if let Some((first, rest)) = folders.split_first() {
        let mut text = format!("try --home {}", home.join(first).display());
        if !rest.is_empty() {
            let names: Vec<_> = rest.iter().map(|name| name.display().to_string()).collect();
            text.push_str(&format!(" (or there: {})", names.join(", ")));
        }
        text
    } else if home.join(ADMIN_FILE).is_file() {
        format!("copy its {ADMIN_FILE} to <admin-folder>/{CREDENTIALS_FILE} and use --home <admin-folder> (docs/admin-guide.md)")
    } else {
        "use --home <admin-folder>, or set one up (docs/admin-guide.md)".into()
    };
    CoorError::Config(format!(
        "this command needs an admin credential; none in {}; {next}; it is the broker admin_secret, or a token of channel {} with the role admin (coor token: or channel-admin)",
        home.display(),
        channel.as_str()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::install::secret_file::write_new_private;

    fn temp_home(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("coor-admin-cred-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn put(dir: &Path, text: &str) {
        write_new_private(&dir.join(CREDENTIALS_FILE), text).unwrap();
    }

    fn error(home: &Path) -> String {
        let channel = Channel::parse("example/repo").unwrap();
        let err = load_admin(home, &channel).unwrap_err();
        assert_eq!(err.exit_code(), 2);
        let text = err.to_string();
        assert!(!text.contains("FAKE"), "{text}");
        text
    }

    #[test]
    fn the_error_names_the_folders_that_can_have_an_admin_credential() {
        let home = temp_home("folders");
        // The secret is sure. A token counts only in a folder named for an admin.
        put(&home.join("operator"), "admin_secret = \"FAKE-secret\"\n");
        put(&home.join("admin"), "token = \"FAKE-admin-token\"\n");
        put(&home.join("worker-1"), "token = \"FAKE-worker-token\"\n");
        // No token for this channel, and a file that is not valid.
        put(
            &home.join("other-admin"),
            "[tokens]\n\"example/other\" = \"FAKE-other\"\n",
        );
        put(&home.join("bad-admin"), "FAKE not toml [");
        let text = error(&home);
        let want = format!(
            "none in {}; try --home {} (or there: admin); ",
            home.display(),
            home.join("operator").display()
        );
        assert!(text.contains(&want), "{text}");
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn the_error_names_at_most_three_folders() {
        let home = temp_home("many");
        for name in ["a", "b", "c", "d"] {
            put(&home.join(name), "admin_secret = \"FAKE-secret\"\n");
        }
        let text = error(&home);
        assert!(text.contains("(or there: b, c); "), "{text}");
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn with_no_admin_folder_the_error_names_the_install_file_or_the_guide() {
        let home = temp_home("none");
        let text = error(&home);
        assert!(text.contains("docs/admin-guide.md"), "{text}");
        assert!(!text.contains(ADMIN_FILE), "{text}");
        write_new_private(&home.join(ADMIN_FILE), "admin_secret = \"FAKE-secret\"\n").unwrap();
        let text = error(&home);
        assert!(text.contains("copy its credentials-admin to"), "{text}");
        assert!(text.contains("docs/admin-guide.md"), "{text}");
        // The settings folder itself does not have to exist.
        std::fs::remove_dir_all(&home).unwrap();
        assert!(error(&home).contains("or set one up"));
    }

    #[test]
    fn a_file_with_no_credential_for_the_channel_gives_the_admin_error() {
        for (n, text) in [
            "groups = 1\n",
            "[console_tokens]\n\"example/repo\" = \"FAKE-console\"\n",
            "[tokens]\n\"example/other\" = \"FAKE-other\"\n",
        ]
        .iter()
        .enumerate()
        {
            let home = temp_home(&format!("channel-{n}"));
            put(&home, text);
            let text = error(&home);
            assert!(text.contains("needs an admin credential"), "{text}");
            std::fs::remove_dir_all(home).unwrap();
        }
    }

    /// A bad file keeps the error that says what is wrong with it.
    #[test]
    fn a_bad_credential_keeps_its_own_error() {
        for (n, (text, want)) in [
            ("admin_secret = \"FAKE bad\"\n", "admin_secret = \"...\""),
            ("token = \"FAKE bad\"\n", "token = \"...\""),
            ("[tokens]\n\"bad\" = \"FAKE\"\n", "invalid channel key"),
            ("FAKE not toml [", "is not valid"),
        ]
        .iter()
        .enumerate()
        {
            let home = temp_home(&format!("bad-{n}"));
            put(&home, text);
            let text = error(&home);
            assert!(text.contains(want), "{text}");
            assert!(!text.contains("needs an admin credential"), "{text}");
            std::fs::remove_dir_all(home).unwrap();
        }
    }
}
