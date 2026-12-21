//! The settings folders of the local mock broker: config.toml and credentials for one agent, as `coor` reads them (docs/protocol.md section 1).

use std::path::PathBuf;

use super::{unique, write_credentials, Broker, CHANNEL};

impl Broker {
    /// A settings folder for one more agent, with a token of its own.
    pub fn agent_home(&self, agent_id: &str) -> PathBuf {
        let token = format!("{}-{agent_id}", self.token());
        self.state
            .agents
            .lock()
            .unwrap()
            .insert(token.clone(), agent_id.to_string());
        let home = self.home(agent_id);
        write_credentials(&home, &format!("token = \"{token}\"\n"), 0o600);
        home
    }

    /// Make a settings folder for this broker: config.toml and credentials (0600).
    pub fn home(&self, agent_id: &str) -> PathBuf {
        let home = std::env::temp_dir().join(format!("coor-test-{}", unique()));
        // `create_dir`, not `create_dir_all`: the folder must be new.
        std::fs::create_dir(&home).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        std::fs::write(
            home.join("config.toml"),
            format!(
                "worker_url = \"{}\"\nchannel = \"{CHANNEL}\"\nagent_id = \"{agent_id}\"\ngroups = [\"worker\"]\n",
                self.url()
            ),
        )
        .unwrap();
        write_credentials(&home, &format!("token = \"{}\"\n", self.token()), 0o600);
        home
    }
}
