//! Release selection and checked installation using GitHub Releases (latest tag: release_latest.rs) and gh attestations (docs.github.com).

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::CoorError;
use crate::install::version;

pub const USAGE: &str = "Usage: coor self-update [--to <vX.Y.Z>] [--force]\n\nInstall the release that the configured broker runs, or the selected tag,\nover this executable. The broker URL (worker_url or COOR_WORKER_URL) is\nenough; no channel is needed. A dev broker or no broker URL: the latest\nrelease. Never above pinned_version of config.toml (--to with --force can).\nRefuse a downgrade unless --force is set. Requires sh and curl on Unix,\nor PowerShell on Windows. If gh is present, require its attestation check.\n";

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

/// A unique staging directory that only the user can open. It is next to the
/// destination, not in the temporary folder.
pub struct TempDir {
    pub path: PathBuf,
}

impl TempDir {
    /// A directory in the temporary folder, for the tests.
    #[cfg(test)]
    pub fn new() -> Result<Self, CoorError> {
        Self::in_folder(&std::env::temp_dir())
    }

    /// A directory in `parent`, which must exist.
    pub fn in_folder(parent: &Path) -> Result<Self, CoorError> {
        let mut random = [0_u8; 16];
        getrandom::fill(&mut random)
            .map_err(|_| CoorError::Io("cannot make a staging directory name".into()))?;
        let suffix: String = random.iter().map(|b| format!("{b:02x}")).collect();
        let path = parent.join(format!(".coor-release-{suffix}"));
        let builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        let builder = {
            let mut private = builder;
            std::os::unix::fs::DirBuilderExt::mode(&mut private, 0o700);
            private
        };
        builder.create(&path).map_err(|err| {
            CoorError::Io(format!(
                "cannot create a staging directory in {}: {err}",
                parent.display()
            ))
        })?;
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
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let stage = TempDir::in_folder(parent)?;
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
    // Issue #532: the pin of the settings folder is the newest release to install.
    let pin = crate::pin::of_env(env)?;
    let asked = tag.is_some();
    // Issue #275: the default target is the broker version, not the newest release.
    let tag = match tag {
        Some(tag) => tag,
        None => {
            use crate::release_target::{note, resolve, Target};
            let diag = &mut crate::shown::stderr();
            match resolve(env, diag)? {
                Target::Broker(tag) => {
                    note(diag, &format!("the broker runs {tag}"))?;
                    tag
                }
                Target::Latest(reason) => {
                    note(diag, &format!("{reason}; using the latest release"))?;
                    crate::release_latest::latest(diag)?
                }
            }
        }
    };
    use crate::pin::{choose, Choice};
    let tag = match choose(crate::VERSION, tag, asked, force, pin.as_deref())? {
        Choice::Install { tag, note } => {
            if let Some(text) = note {
                crate::release_target::note(&mut crate::shown::stderr(), &text)?;
            }
            tag
        }
        Choice::Hold(why) => return crate::release_target::note(&mut crate::shown::stderr(), &why),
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

    #[cfg(unix)]
    #[test]
    fn only_the_user_can_open_the_staging_directory() {
        use std::os::unix::fs::PermissionsExt;
        let stage = TempDir::new().unwrap();
        let mode = std::fs::metadata(&stage.path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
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

    /// The Windows installer runs from its last line only (#649). A bad tag
    /// stops the full script before each download.
    #[cfg(windows)]
    #[test]
    fn a_windows_installer_without_its_last_line_does_nothing() {
        let full = include_str!("../../scripts/install.ps1");
        let cut = full.trim_end().strip_suffix("Install-Coor").unwrap();
        let stage = TempDir::new().unwrap();
        for (text, starts) in [(full, true), (cut, false)] {
            let script = stage.path.join("install.ps1");
            std::fs::write(&script, text).unwrap();
            let output = Command::new("powershell.exe")
                .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy"])
                .args(["Bypass", "-File"])
                .arg(&script)
                .arg("bad")
                .output()
                .unwrap();
            let error = String::from_utf8_lossy(&output.stderr);
            assert_eq!(output.status.success(), !starts, "{error}");
            assert_eq!(error.contains("Invalid release tag"), starts, "{error}");
            assert!(output.stdout.is_empty());
        }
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
