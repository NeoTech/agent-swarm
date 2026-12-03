//! Default self-update target of issue #275: the release that the broker runs, from the health route of docs/protocol.md.

use serde_json::Value;

use crate::error::CoorError;
use crate::release::check_tag;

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

/// Ask the broker of the default settings. No settings: the latest release.
pub fn resolve(
    env: &dyn Fn(&str) -> Option<String>,
    diag: &mut dyn std::io::Write,
) -> Result<Target, CoorError> {
    let settings = match crate::settings::load(&crate::settings::Overrides::default(), env) {
        Ok(settings) => settings,
        Err(error) => {
            note(diag, &format!("no broker settings ({error})"))?;
            return Ok(Target::Latest("no broker is set up"));
        }
    };
    let health = crate::http::health(&settings.endpoint).map_err(|error| {
        CoorError::BrokerUnreachable(format!(
            "{error}; cannot read the broker version. Use --to <vX.Y.Z> to select a release"
        ))
    })?;
    from_health(&health)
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
}
