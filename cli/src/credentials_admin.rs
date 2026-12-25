//! The credential of an admin command, and the error that names an admin folder when there is none; behaviour from NeoTech/agent-swarm#426, folders from docs/admin-guide.md ("Install the broker").

use std::path::{Path, PathBuf};

use super::{agent_token, broker, invalid, read, select, CredentialsFile, Token, CREDENTIALS_FILE};
use crate::channel::Channel;
use crate::endpoint::Endpoint;
use crate::error::CoorError;
use crate::install::admin::ADMIN_FILE;

/// The most admin folders that one error names.
const MAX_FOLDERS: usize = 3;

/// Read the broker admin secret or the token for the selected channel.
pub fn load_admin(home: &Path, channel: &Channel, endpoint: &Endpoint) -> Result<Token, CoorError> {
    let no_file = std::fs::metadata(home.join(CREDENTIALS_FILE))
        .is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound);
    if no_file {
        return Err(no_admin(home, channel));
    }
    let (path, parsed) = read(home)?;
    match parsed.admin_secret.as_deref() {
        Some(secret) => {
            let secret = Token::new(secret).ok_or_else(|| invalid(&path, "admin_secret"))?;
            broker::check(&path, &parsed, broker::ADMIN_SECRET, endpoint)?;
            Ok(secret)
        }
        None if has_token(&parsed, channel) => agent_token(&path, &parsed, channel, endpoint),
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
/// credential. A folder with an `admin_secret` comes first. The file does not
/// show the role of a token, so a folder with only a token counts when "admin"
/// is in its name. Such a folder with a file that coor refuses (for example,
/// it is not private) comes last: `--home` then shows what is wrong with it.
fn admin_folders(home: &Path, channel: &Channel) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(home) else {
        return Vec::new();
    };
    let mut found: Vec<(u8, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let dir = entry.path();
            // `read` opens the file, and the open of a pipe can wait for ever.
            if !dir.join(CREDENTIALS_FILE).is_file() {
                return None;
            }
            let name = PathBuf::from(entry.file_name());
            let named = name
                .to_string_lossy()
                .to_ascii_lowercase()
                .contains("admin");
            let rank = match read(&dir) {
                Ok((_, file)) if file.admin_secret.as_deref().and_then(Token::new).is_some() => 0,
                Ok((path, file)) if named && select(&path, &file, channel).is_ok() => 1,
                Err(_) if named => 2,
                _ => return None,
            };
            Some((rank, name))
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
        "this command needs an admin credential; none in {}; {next}; it is the broker admin_secret, or a token of channel {} with the role admin (for coor token and some coor admin commands, also channel-admin)",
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
        let err = load_admin(
            home,
            &channel,
            &Endpoint::parse("https://broker.example").unwrap(),
        )
        .unwrap_err();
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
        // No token for this channel.
        put(
            &home.join("other-admin"),
            "[tokens]\n\"example/other\" = \"FAKE-other\"\n",
        );
        // A bad file counts only in a folder named for an admin, and comes last.
        put(&home.join("a-bad-admin"), "FAKE not toml [");
        put(&home.join("a-bad-one"), "FAKE not toml [");
        let text = error(&home);
        let want = format!(
            "none in {}; try --home {} (or there: admin, a-bad-admin); ",
            home.display(),
            home.join("operator").display()
        );
        assert!(text.contains(&want), "{text}");
        std::fs::remove_dir_all(home).unwrap();
    }

    /// The folder of the hint then says: run chmod 600.
    #[cfg(unix)]
    #[test]
    fn an_admin_folder_with_a_file_that_is_not_private_is_named() {
        use std::os::unix::fs::PermissionsExt;
        let home = temp_home("mode");
        let admin = home.join("admin");
        put(&admin, "admin_secret = \"FAKE-secret\"\n");
        std::fs::set_permissions(
            admin.join(CREDENTIALS_FILE),
            std::fs::Permissions::from_mode(0o644),
        )
        .unwrap();
        let want = format!("try --home {}; ", admin.display());
        assert!(error(&home).contains(&want));
        assert!(error(&admin).contains("chmod 600"));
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
