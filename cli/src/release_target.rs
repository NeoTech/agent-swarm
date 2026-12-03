//! Default self-update target of issue #275: the release that the broker runs, from the health route of docs/protocol.md.

use serde_json::Value;

use crate::error::CoorError;
use crate::release::check_tag;
use crate::settings;

/// Where `coor self-update` without `--to` gets its tag.
#[derive(Debug, PartialEq, Eq)]
pub enum Target {
    /// The release tag that the broker runs.
    Broker(String),
    /// Use the latest GitHub release, for the given reason.
    Latest(&'static str),
}

/// The target from a `/health` answer. A dev or prerelease broker keeps the earlier behaviour.
pub fn from_health(health: &Value) -> Result<Target, CoorError> {
    let Some(version) = health["version"].as_str() else {
        return Ok(Target::Latest("the broker did not report a build version"));
    };
    // Build metadata does not change the release (SemVer 2.0.0 item 10).
    let release = version.split('+').next().unwrap_or("");
    if release.contains('-') {
        return Ok(Target::Latest("the broker runs a dev build"));
    }
    let tag = format!("v{release}");
    check_tag(&tag)
        .map_err(|_| CoorError::Protocol("the broker health reports an invalid version".into()))?;
    Ok(Target::Broker(tag))
}

/// Ask the broker of the default settings. No broker endpoint: the latest release.
/// Each other settings error stops, so that a broken config.toml cannot put the client ahead of its broker.
pub fn resolve(
    env: &dyn Fn(&str) -> Option<String>,
    diag: &mut dyn std::io::Write,
) -> Result<Target, CoorError> {
    let settings = match settings::load(&settings::Overrides::default(), env) {
        Ok(settings) => settings,
        Err(error) => match endpoint_is_set(env) {
            Ok(false) => {
                note(diag, &format!("no broker settings ({error})"))?;
                return Ok(Target::Latest("no broker is set up"));
            }
            Ok(true) => return Err(settings_error(error)),
            Err(file_error) => return Err(settings_error(file_error)),
        },
    };
    let health = crate::http::health(&settings.endpoint).map_err(|error| {
        CoorError::BrokerUnreachable(format!(
            "{error}; cannot read the broker version. Use --to <vX.Y.Z> to select a release"
        ))
    })?;
    from_health(&health)
}

/// True when `COOR_WORKER_URL` or the `worker_url` of config.toml names a broker.
/// An unreadable or malformed config.toml is an error, not "no broker".
fn endpoint_is_set(env: &dyn Fn(&str) -> Option<String>) -> Result<bool, CoorError> {
    let set = |value: Option<String>| value.is_some_and(|v| !v.trim().is_empty());
    if set(env(settings::ENV_WORKER_URL)) {
        return Ok(true);
    }
    let Ok(home) = settings::home_dir(&settings::Overrides::default(), env) else {
        return Ok(false);
    };
    let file = settings::read_config(&home.join(settings::CONFIG_FILE))?;
    Ok(set(file.worker_url))
}

fn settings_error(error: CoorError) -> CoorError {
    CoorError::Config(format!(
        "{error}; cannot read the broker version. Fix the settings or use --to <vX.Y.Z> to select a release"
    ))
}

pub fn note(diag: &mut dyn std::io::Write, text: &str) -> Result<(), CoorError> {
    writeln!(diag, "coor self-update: {text}")
        .map_err(|err| CoorError::Io(format!("cannot write to stderr: {err}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_release_broker_is_the_target() {
        assert_eq!(
            from_health(&json!({"version": "0.4.2"})).unwrap(),
            Target::Broker("v0.4.2".into())
        );
        assert_eq!(
            from_health(&json!({"version": "0.4.2+abc1234"})).unwrap(),
            Target::Broker("v0.4.2".into())
        );
    }

    #[test]
    fn a_dev_or_silent_broker_keeps_the_latest_release() {
        assert!(matches!(
            from_health(&json!({"version": "0.4.3-dev.2+abc1234"})).unwrap(),
            Target::Latest(_)
        ));
        assert!(matches!(
            from_health(&json!({})).unwrap(),
            Target::Latest(_)
        ));
    }

    #[test]
    fn a_bad_version_is_refused() {
        for bad in ["", "1.2", "01.2.3", "1.2.3/../x", "v1.2.3"] {
            assert!(from_health(&json!({ "version": bad })).is_err(), "{bad}");
        }
    }

    #[test]
    fn no_settings_gives_the_latest_release() {
        let dir = std::env::temp_dir().join(format!("coor-275-{}", std::process::id()));
        let home = dir.to_string_lossy().into_owned();
        let env = move |key: &str| (key == "COOR_HOME").then(|| home.clone());
        let mut diag = Vec::new();
        assert!(matches!(
            resolve(&env, &mut diag).unwrap(),
            Target::Latest(_)
        ));
        assert!(String::from_utf8(diag)
            .unwrap()
            .contains("no broker settings"));
    }

    /// A settings folder with the given config.toml, and an environment that points to it.
    fn home_with(
        name: &str,
        config: &str,
        extra: Option<(&'static str, &'static str)>,
    ) -> impl Fn(&str) -> Option<String> {
        let dir = std::env::temp_dir().join(format!("coor-275-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(settings::CONFIG_FILE), config).unwrap();
        let home = dir.to_string_lossy().into_owned();
        move |key: &str| match extra {
            Some((k, v)) if k == key => Some(v.to_string()),
            _ => (key == settings::ENV_HOME).then(|| home.clone()),
        }
    }

    fn refused(env: &dyn Fn(&str) -> Option<String>) -> String {
        let mut diag = Vec::new();
        let error = resolve(env, &mut diag).unwrap_err();
        assert!(matches!(error, CoorError::Config(_)), "{error:?}");
        assert!(diag.is_empty(), "no fallback note");
        error.to_string()
    }

    #[test]
    fn a_malformed_config_stops_and_names_to() {
        let env = home_with(
            "bad-toml",
            "worker_url = \"https://b.example.dev\"\nchannel = [",
            None,
        );
        let text = refused(&env);
        assert!(
            text.contains("is not valid") && text.contains("--to"),
            "{text}"
        );
    }

    #[test]
    fn a_broker_with_a_bad_channel_stops() {
        let config = "worker_url = \"https://b.example.dev\"\nchannel = \"o/r\"\n";
        let env = home_with(
            "bad-channel",
            config,
            Some((settings::ENV_CHANNEL, "not a channel")),
        );
        assert!(refused(&env).contains("--to"));
    }

    #[test]
    fn a_broker_url_from_the_environment_with_no_channel_stops() {
        let env = home_with(
            "env-url",
            "",
            Some((settings::ENV_WORKER_URL, "https://b.example.dev")),
        );
        assert!(refused(&env).contains("channel"));
    }

    #[test]
    fn a_config_without_worker_url_keeps_the_latest_release() {
        let env = home_with("no-url", "channel = \"o/r\"\n", None);
        let mut diag = Vec::new();
        assert!(matches!(
            resolve(&env, &mut diag).unwrap(),
            Target::Latest(_)
        ));
        assert!(!diag.is_empty());
    }
}
