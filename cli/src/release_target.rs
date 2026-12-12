//! Default self-update target of issue #275: the release that the broker runs, from the health route of docs/protocol.md.

use serde_json::Value;

use crate::endpoint::Endpoint;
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
    resolve_with(env, diag, &crate::http::health)
}

/// `resolve` with the health request as a parameter, so that a test needs no network.
pub fn resolve_with(
    env: &dyn Fn(&str) -> Option<String>,
    diag: &mut dyn std::io::Write,
    health: &dyn Fn(&Endpoint) -> Result<Value, CoorError>,
) -> Result<Target, CoorError> {
    let endpoint = match broker_endpoint(env, diag).map_err(settings_error)? {
        Some(endpoint) => endpoint,
        None => return Ok(Target::Latest("no broker is set up")),
    };
    let health = health(&endpoint).map_err(|error| {
        CoorError::BrokerUnreachable(format!(
            "{error}; cannot read the broker version. Use --to <vX.Y.Z> to select a release"
        ))
    })?;
    from_health(&health)
}

/// The broker of the default settings, or `None` when `COOR_WORKER_URL` and the
/// `worker_url` of config.toml are both empty. An unreadable or malformed config.toml
/// is an error, not "no broker".
///
/// Issue #416: the broker version comes from `/health`, which needs no channel. Each
/// agent has its own settings folder, so the default folder often has a `worker_url`
/// and no channel. Then only the `worker_url` is used. A channel that is set must be
/// valid, so the full settings are checked.
fn broker_endpoint(
    env: &dyn Fn(&str) -> Option<String>,
    diag: &mut dyn std::io::Write,
) -> Result<Option<Endpoint>, CoorError> {
    let flags = settings::Overrides::default();
    let file = match settings::home_dir(&flags, env) {
        Ok(home) => settings::read_config(&home.join(settings::CONFIG_FILE))?,
        Err(error) if !is_set(env(settings::ENV_WORKER_URL)) => {
            note(
                diag,
                &format!("no settings folder ({error}); an update does not need a broker"),
            )?;
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    // The same order as settings::load: the environment, then the file.
    let Some(url) = env(settings::ENV_WORKER_URL)
        .or(file.worker_url)
        .filter(|url| !url.trim().is_empty())
    else {
        note(
            diag,
            &format!(
                "no broker URL is set (worker_url in {} or {}); an update does not need a broker",
                settings::CONFIG_FILE,
                settings::ENV_WORKER_URL
            ),
        )?;
        return Ok(None);
    };
    if is_set(env(settings::ENV_CHANNEL).or(file.channel)) {
        return settings::load(&flags, env).map(|settings| Some(settings.endpoint));
    }
    let endpoint = Endpoint::parse(&url)?;
    note(
        diag,
        "no channel is set; the broker URL is enough to read the broker version",
    )?;
    Ok(Some(endpoint))
}

fn is_set(value: Option<String>) -> bool {
    value.is_some_and(|v| !v.trim().is_empty())
}

fn settings_error(error: CoorError) -> CoorError {
    CoorError::Config(format!(
        "{error}; cannot read the broker version. Fix the settings or use --to <vX.Y.Z> to select a release"
    ))
}

/// One information line. The `note:` mark keeps it apart from an error line,
/// which also starts with `coor self-update:` (issue #454).
pub fn note(diag: &mut dyn std::io::Write, text: &str) -> Result<(), CoorError> {
    writeln!(diag, "coor self-update: note: {text}")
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
        // Issue #454: the line reads as a note, not as an error or an order.
        let diag = String::from_utf8(diag).unwrap();
        assert_eq!(
            diag,
            "coor self-update: note: no broker URL is set (worker_url in config.toml or \
             COOR_WORKER_URL); an update does not need a broker\n"
        );
    }

    #[test]
    fn each_line_is_marked_as_a_note() {
        let mut diag = Vec::new();
        note(&mut diag, "the broker runs v0.1.14").unwrap();
        assert_eq!(
            String::from_utf8(diag).unwrap(),
            "coor self-update: note: the broker runs v0.1.14\n"
        );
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

    /// Resolve with a fake `/health` that answers `version` and records the health URL.
    fn asked(env: &dyn Fn(&str) -> Option<String>, version: &str) -> (Target, String, String) {
        let url = std::cell::RefCell::new(String::new());
        let health = |endpoint: &Endpoint| {
            *url.borrow_mut() = endpoint.health_url()?;
            Ok(serde_json::json!({ "version": version }))
        };
        let mut diag = Vec::new();
        let target = resolve_with(env, &mut diag, &health).unwrap();
        (target, url.into_inner(), String::from_utf8(diag).unwrap())
    }

    /// Issue #416: the default config.toml holds only `worker_url`.
    #[test]
    fn a_broker_url_in_the_file_with_no_channel_asks_the_broker() {
        let env = home_with("file-url", "worker_url = \"https://b.example.dev\"\n", None);
        let (target, url, diag) = asked(&env, "0.1.12");
        assert_eq!(target, Target::Broker("v0.1.12".into()));
        assert_eq!(url, "https://b.example.dev/health");
        assert!(diag.contains("no channel"), "{diag}");
    }

    #[test]
    fn a_broker_url_from_the_environment_with_no_channel_asks_the_broker() {
        let env = home_with(
            "env-url",
            "",
            Some((settings::ENV_WORKER_URL, "https://b.example.dev")),
        );
        let (target, url, _) = asked(&env, "0.1.12");
        assert_eq!(target, Target::Broker("v0.1.12".into()));
        assert_eq!(url, "https://b.example.dev/health");
    }

    #[test]
    fn a_dev_broker_with_no_channel_keeps_the_latest_release() {
        let env = home_with("dev-url", "worker_url = \"https://b.example.dev\"\n", None);
        let (target, _, _) = asked(&env, "0.1.13-dev.1+abc1234");
        assert!(matches!(target, Target::Latest(_)), "{target:?}");
    }

    #[test]
    fn full_settings_ask_the_broker() {
        let config = "worker_url = \"https://b.example.dev\"\nchannel = \"o/r\"\n";
        let env = home_with("full", config, None);
        let (target, url, diag) = asked(&env, "0.1.12");
        assert_eq!(target, Target::Broker("v0.1.12".into()));
        assert_eq!(url, "https://b.example.dev/health");
        assert!(diag.is_empty(), "{diag}");
    }

    #[test]
    fn a_bad_broker_url_with_no_channel_stops() {
        let env = home_with("bad-url", "worker_url = \"ftp://b.example.dev\"\n", None);
        let text = refused(&env);
        assert!(
            text.contains("worker_url") && text.contains("--to"),
            "{text}"
        );
    }

    #[test]
    fn an_unreachable_broker_names_to() {
        let env = home_with("down", "worker_url = \"https://b.example.dev\"\n", None);
        let down = |_: &Endpoint| Err(CoorError::Transport("connection refused".into()));
        let mut diag = Vec::new();
        let error = resolve_with(&env, &mut diag, &down).unwrap_err();
        assert!(
            matches!(error, CoorError::BrokerUnreachable(_)),
            "{error:?}"
        );
        assert!(error.to_string().contains("--to"), "{error}");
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
