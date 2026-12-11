//! Release selection and checked installation using the GitHub Releases API and gh attestations (docs.github.com).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use crate::error::CoorError;
use crate::install::version;

pub const USAGE: &str = "Usage: coor self-update [--to <vX.Y.Z>] [--force]\n\nInstall the release that the configured broker runs, or the selected tag,\nover this executable. The broker URL (worker_url or COOR_WORKER_URL) is\nenough; no channel is needed. A dev broker or no broker URL: the latest\nrelease. Refuse a downgrade unless --force is set. Requires sh and curl on Unix,\nor PowerShell on Windows. If gh is present, require its attestation check.\n";

pub fn check_tag(tag: &str) -> Result<(), CoorError> {
    let valid = tag.strip_prefix('v').is_some_and(|text| {
        let parts: Vec<_> = text.split('.').collect();
        parts.len() == 3
            && parts.iter().all(|p| {
                !p.is_empty()
                    && p.len() <= 9
                    && (p.len() == 1 || !p.starts_with('0'))
                    && p.bytes().all(|b| b.is_ascii_digit())
            })
    });
    if valid {
        Ok(())
    } else {
        Err(CoorError::Usage("release tag must be vX.Y.Z".into()))
    }
}

pub fn check_upgrade(current: &str, tag: &str, force: bool) -> Result<(), CoorError> {
    check_tag(tag)?;
    match version::is_newer(current, &tag[1..]) {
        Some(true) if !force => Err(CoorError::Usage(
            "refuse a downgrade; use --force to install an older release".into(),
        )),
        Some(_) => Ok(()),
        None => Err(CoorError::Config("cannot compare release versions".into())),
    }
}

fn latest() -> Result<String, CoorError> {
    let failure = |_| CoorError::Transport("cannot read the latest GitHub release".into());
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(60)))
        .user_agent("coor-release-installer")
        .build()
        .into();
    let url = crate::url_check::checked_url(
        "https://api.github.com/repos/NeoTech/agent-swarm/releases/latest".into(),
    )?;
    let text = agent
        .get(&url)
        .call()
        .map_err(failure)?
        .body_mut()
        .with_config()
        .limit(1024 * 1024)
        .read_to_string()
        .map_err(failure)?;
    let data: serde_json::Value = serde_json::from_str(&text)
        .map_err(|_| CoorError::Protocol("invalid GitHub release response".into()))?;
    let tag = data["tag_name"]
        .as_str()
        .ok_or_else(|| CoorError::Protocol("release has no tag".into()))?;
    check_tag(tag)?;
    Ok(tag.into())
}

/// A unique staging directory. It never reads the settings folder.
pub struct TempDir {
    pub path: PathBuf,
}

impl TempDir {
    pub fn new() -> Result<Self, CoorError> {
        let mut random = [0_u8; 16];
        getrandom::fill(&mut random)
            .map_err(|_| CoorError::Io("cannot make a staging directory name".into()))?;
        let suffix: String = random.iter().map(|b| format!("{b:02x}")).collect();
        let path = std::env::temp_dir().join(format!("coor-release-{suffix}"));
        std::fs::create_dir(&path)
            .map_err(|_| CoorError::Io("cannot create a staging directory".into()))?;
        Ok(Self { path })
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        if std::fs::remove_dir_all(&self.path).is_err() {
            eprintln!("coor release: cannot remove the staging directory");
        }
    }
}

/// What the installer puts at the destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asset {
    /// A Worker bundle folder (`coor install`).
    Worker,
    /// The CLI over a coor that runs now. The installer gives no first-install hints (#416).
    Update,
}

impl Asset {
    /// The kind argument of scripts/install.sh and scripts/install.ps1.
    pub fn kind(self) -> &'static str {
        match self {
            Asset::Worker => "worker",
            Asset::Update => "update",
        }
    }
}

/// The one line that a completed update prints (#416).
pub fn updated_line(current: &str, tag: &str) -> String {
    format!("Updated coor {current} -> {}", tag.trim_start_matches('v'))
}

/// Run the same checked installer as a first installation. Never execute the asset.
pub fn install_asset(tag: &str, destination: &Path, asset: Asset) -> Result<(), CoorError> {
    check_tag(tag)?;
    let stage = TempDir::new()?;
    let windows = std::env::consts::OS == "windows";
    let script = stage
        .path
        .join(if windows { "install.ps1" } else { "install.sh" });
    let text = if windows {
        include_str!("../../scripts/install.ps1")
    } else {
        include_str!("../../scripts/install.sh")
    };
    std::fs::write(&script, text)
        .map_err(|_| CoorError::Io("cannot write the release installer".into()))?;
    let mut command = Command::new(if windows { "powershell.exe" } else { "sh" });
    if windows {
        command.args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ]);
    }
    let status = command
        .arg(&script)
        .arg(tag)
        .arg(destination)
        .arg(asset.kind())
        .status()
        .map_err(|err| CoorError::Io(format!("cannot start the release installer: {err}")))?;
    if !status.success() {
        return Err(CoorError::Io(
            "release installation failed; see diagnostics".into(),
        ));
    }
    Ok(())
}

pub fn self_update(
    words: &[String],
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<(), CoorError> {
    let mut tag = None;
    let mut force = false;
    let mut args = words.iter();
    while let Some(word) = args.next() {
        match word.as_str() {
            "--help" | "-h" if words.len() == 1 => {
                use std::io::Write;
                return std::io::stdout()
                    .write_all(USAGE.as_bytes())
                    .map_err(|_| CoorError::Io("cannot write help".into()));
            }
            "--force" if !force => force = true,
            "--to" if tag.is_none() => {
                let value = args
                    .next()
                    .ok_or_else(|| CoorError::Usage("--to needs a tag".into()))?;
                check_tag(value)?;
                tag = Some(value.clone());
            }
            _ => return Err(CoorError::Usage(USAGE.into())),
        }
    }
    // Issue #275: the default target is the broker version, not the newest release.
    let tag = match tag {
        Some(tag) => tag,
        None => {
            use crate::release_target::{note, resolve, Target};
            let diag = &mut std::io::stderr();
            match resolve(env, diag)? {
                Target::Broker(tag) => {
                    note(diag, &format!("the broker runs {tag}"))?;
                    tag
                }
                Target::Latest(reason) => {
                    note(diag, &format!("{reason}; using the latest release"))?;
                    latest()?
                }
            }
        }
    };
    check_upgrade(crate::VERSION, &tag, force)?;
    let executable =
        std::env::current_exe().map_err(|_| CoorError::Io("cannot find this executable".into()))?;
    install_asset(&tag, &executable, Asset::Update)?;
    use std::io::Write;
    writeln!(std::io::stdout(), "{}", updated_line(crate::VERSION, &tag))
        .map_err(|_| CoorError::Io("cannot write to stdout".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_strict_and_safe_in_urls() {
        for tag in ["v0.1.0", "v12.34.56"] {
            assert!(check_tag(tag).is_ok());
        }
        for tag in [
            "0.1.0",
            "v01.2.3",
            "v1.2.3-rc.1",
            "v1.2.3/../x",
            "v1.2.3\n",
            "v1.2.3+meta",
            "v1.2",
        ] {
            assert!(check_tag(tag).is_err());
        }
    }

    #[test]
    fn an_update_says_only_updated() {
        assert_eq!(
            updated_line("0.1.11", "v0.1.12"),
            "Updated coor 0.1.11 -> 0.1.12"
        );
        assert_eq!(Asset::Update.kind(), "update");
        assert_eq!(Asset::Worker.kind(), "worker");
    }

    #[test]
    fn downgrade_requires_force() {
        assert!(check_upgrade("0.2.0", "v0.1.0", false).is_err());
        assert!(check_upgrade("0.2.0", "v0.1.0", true).is_ok());
        assert!(check_upgrade("0.1.0-dev.9+abc1234", "v0.1.0", false).is_ok());
        assert!(check_upgrade("0.1.0", "v0.1.0", false).is_ok());
        assert!(check_upgrade("0.1.0", "v0.2.0", false).is_ok());
        assert!(check_upgrade("unknown", "v0.2.0", true).is_err());
    }
}
