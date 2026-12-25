//! The token of a credentials file for `--token-file` (NeoTech/agent-swarm#378, #434); reads the `token = "..."` file that `coor token issue --out` writes (docs/protocol.md, section 13) and the `[tokens]` table that `coor login` writes (docs/tokens.md).

use std::io::Read;
use std::path::Path;

use crate::credentials::{self, Token};
use crate::error::CoorError;
use crate::settings::Settings;

use super::broker::{checked_token, NewToken};

/// The longest permitted file, as for `credentials`.
const MAX_BYTES: u64 = 16 * 1024;

/// Read the token of a credentials file for the channel of the settings and
/// check it with the broker, as `stdin_token` does.
pub(crate) fn file_token(settings: &Settings, path: &Path) -> Result<NewToken, CoorError> {
    checked_token(settings, read(path, settings)?, "in the token file")
}

/// Read the token for the channel and the broker of `settings`: its entry in `[tokens]`, else the `token`
/// line. The file must be a regular file that other users cannot read. No
/// error text holds a part of the file.
pub(crate) fn read(path: &Path, settings: &Settings) -> Result<Token, CoorError> {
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
    credentials::token_in(path, &text, &settings.channel, &settings.endpoint).map_err(|err| {
        CoorError::Usage(format!(
            "--token-file: {err}; give a file of coor token issue --out (the line token) or of coor login for this channel (an entry in [tokens])"
        ))
    })
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::channel::Channel;
    use std::os::unix::fs::PermissionsExt;

    /// A new folder that its drop removes.
    struct Dir(std::path::PathBuf);

    impl Dir {
        fn new(name: &str) -> Dir {
            let dir =
                std::env::temp_dir().join(format!("coor-token-file-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Dir(dir)
        }

        fn write(&self, name: &str, text: &str, mode: u32) -> std::path::PathBuf {
            let path = self.0.join(name);
            std::fs::write(&path, text).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
            path
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn endpoint(url: &str) -> crate::endpoint::Endpoint {
        crate::endpoint::Endpoint::parse(url).unwrap()
    }

    fn settings(channel: &str) -> Settings {
        Settings {
            home: "unused".into(),
            endpoint: endpoint("https://broker.example"),
            channel: Channel::parse(channel).unwrap(),
            agent_id: None,
            groups: vec![],
        }
    }

    #[test]
    fn the_token_line_is_read_and_bad_files_are_refused_without_the_content() {
        let dir = Dir::new("line");
        let ok = dir.write("ok", "token = \"coor1.abc.def\"\n", 0o600);
        assert_eq!(
            read(&ok, &settings("Test/Repo")).unwrap(),
            Token::new("coor1.abc.def").unwrap()
        );
        for (name, text, mode) in [
            ("open", "token = \"coor1.secretvalue\"\n", 0o644),
            ("none", "other = \"x\"\n", 0o600),
            ("space", "token = \"a b secretvalue\"\n", 0o600),
            ("junk", "not toml secretvalue [\n", 0o600),
            ("admin", "admin_secret = \"secretvalue\"\n", 0o600),
            ("key", "[tokens]\n\"secretvalue\" = \"x\"\n", 0o600),
            (
                "entry",
                "token = \"good\"\n[tokens]\n\"test/repo\" = \"a b secretvalue\"\n",
                0o600,
            ),
            (
                "twice",
                "[tokens]\n\"test/repo\" = \"secretvalue\"\n\"Test/Repo\" = \"b\"\n",
                0o600,
            ),
            (
                "console",
                "[console_tokens]\n\"test/repo\" = \"secretvalue\"\n",
                0o600,
            ),
        ] {
            let path = dir.write(name, text, mode);
            let err = read(&path, &settings("Test/Repo")).unwrap_err();
            assert_eq!(err.exit_code(), 2, "{name}: {err}");
            assert!(!err.to_string().contains("secretvalue"), "{name}: {err}");
        }
        assert!(read(&dir.0.join("missing"), &settings("Test/Repo")).is_err());
        assert!(read(&dir.0, &settings("Test/Repo")).is_err());
    }

    /// The file that `coor login` writes (#434): the entry of the channel.
    #[test]
    fn the_entry_of_the_channel_is_read_from_a_login_file() {
        let dir = Dir::new("login");
        let home = dir.0.join("home");
        for (name, value) in [("Test/Other", "coor1.other"), ("Test/Repo", "coor1.mine")] {
            credentials::store_channel(
                &home,
                &Channel::parse(name).unwrap(),
                &endpoint("https://broker.example"),
                &Token::new(value).unwrap(),
            )
            .unwrap();
        }
        let file = home.join(credentials::CREDENTIALS_FILE);
        let mine = Token::new("coor1.mine").unwrap();
        assert_eq!(read(&file, &settings("Test/Repo")).unwrap(), mine);

        // The token of the file is for the broker that made it (#649).
        let other = Settings {
            endpoint: endpoint("https://other.example"),
            ..settings("Test/Repo")
        };
        let err = read(&file, &other).unwrap_err().to_string();
        assert!(
            err.contains("is for the broker https://broker.example"),
            "{err}"
        );

        // The entry of the channel wins over the token line.
        let both = "token = \"coor1.line\"\n[tokens]\n\"TEST/repo\" = \"coor1.mine\"\n";
        let both = dir.write("both", both, 0o600);
        assert_eq!(read(&both, &settings("Test/Repo")).unwrap(), mine);
        // With no entry of the channel, the token line is the token.
        let third = settings("test/third");
        let line = Token::new("coor1.line").unwrap();
        assert_eq!(read(&both, &third).unwrap(), line);

        // No token of a different channel is used: the error names the fix.
        let err = read(&file, &third).unwrap_err().to_string();
        assert!(
            err.contains("no valid token for channel test/third"),
            "{err}"
        );
        assert!(err.contains("coor login"), "{err}");
        assert!(!err.contains("coor1."), "{err}");
    }
}
