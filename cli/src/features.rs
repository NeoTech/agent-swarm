//! Broker feature check of NeoTech/agent-swarm#276: a newer CLI skips a feature that the `features` list of `GET /health` does not have (docs/protocol.md, section 12).

use serde_json::Value;

use crate::endpoint::Endpoint;
use crate::error::CoorError;
use crate::http;

/// The longest feature name (docs/protocol.md, section 12).
const MAX_NAME: usize = 32;

/// What the health answer says about one feature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Support {
    /// The broker lists the feature.
    Listed,
    /// The broker has a feature list without the feature.
    Missing,
    /// The broker is older than the feature list. The route answer decides.
    Unknown,
}

/// True for a name of the form `[a-z][a-z0-9-]{0,31}`.
pub fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    name.len() <= MAX_NAME
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Read the `features` field of a health answer. A missing field gives
/// `Unknown`. A field that is not a list of valid names is bad broker data.
pub fn support(health: &Value, feature: &str) -> Result<Support, CoorError> {
    let Some(field) = health.get("features") else {
        return Ok(Support::Unknown);
    };
    let bad = || CoorError::Protocol("the health 'features' field is not a list of names".into());
    let list = field.as_array().ok_or_else(bad)?;
    let mut found = false;
    for item in list {
        let name = item
            .as_str()
            .filter(|name| valid_name(name))
            .ok_or_else(bad)?;
        found |= name == feature;
    }
    Ok(if found {
        Support::Listed
    } else {
        Support::Missing
    })
}

/// Refuse a feature that the broker does not list, with the one line and
/// exit code 3 of `CoorError::Unsupported`. An older broker without the
/// list passes: the route answer decides.
pub fn require(health: &Value, feature: &str) -> Result<(), CoorError> {
    match support(health, feature)? {
        Support::Listed | Support::Unknown => Ok(()),
        Support::Missing => {
            let version = health
                .get("version")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            Err(CoorError::Unsupported(format!(
                "broker v{version} has no '{feature}': skipped"
            )))
        }
    }
}

/// Read public health, check the protocol, then check one feature. Call it
/// before a command uses a feature of the table in docs/protocol.md,
/// section 12. The answer is the health value for later use.
pub fn require_on(endpoint: &Endpoint, feature: &str) -> Result<Value, CoorError> {
    let health = http::compatible_health(endpoint)?;
    require(&health, feature)?;
    Ok(health)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::EXIT_UNSUPPORTED;
    use serde_json::json;

    #[test]
    fn a_listed_feature_passes_and_a_missing_one_is_skipped_with_code_3() {
        let health = json!({"version": "0.1.4", "features": ["audit", "preflight"]});
        assert_eq!(support(&health, "preflight"), Ok(Support::Listed));
        assert_eq!(require(&health, "preflight"), Ok(()));
        let err = require(&health, "status").unwrap_err();
        assert_eq!(err.to_string(), "broker v0.1.4 has no 'status': skipped");
        assert_eq!(err.exit_code(), EXIT_UNSUPPORTED);
        assert_eq!(EXIT_UNSUPPORTED, 3);
        assert!(!err.is_transient());
    }

    #[test]
    fn a_broker_without_the_list_leaves_the_decision_to_the_route() {
        let health = json!({"ok": true, "service": "coor", "protocol": 1});
        assert_eq!(support(&health, "status"), Ok(Support::Unknown));
        assert_eq!(require(&health, "status"), Ok(()));
    }

    #[test]
    fn an_empty_list_has_no_feature_and_a_missing_version_says_unknown() {
        let err = require(&json!({"features": []}), "preflight").unwrap_err();
        assert_eq!(
            err.to_string(),
            "broker vunknown has no 'preflight': skipped"
        );
    }

    #[test]
    fn a_bad_list_is_bad_broker_data() {
        for bad in [
            json!({"features": "preflight"}),
            json!({"features": null}),
            json!({"features": [1]}),
            json!({"features": ["Preflight"]}),
            json!({"features": ["pre flight"]}),
            json!({"features": [""]}),
            json!({"features": ["a".repeat(33)]}),
            json!({"features": ["preflight", "-x"]}),
        ] {
            let err = require(&bad, "preflight").unwrap_err();
            assert!(matches!(err, CoorError::Protocol(_)), "{bad}: {err:?}");
            assert_eq!(err.exit_code(), 1);
        }
    }

    #[test]
    fn a_broker_version_with_control_characters_stays_on_one_line() {
        let health = json!({"version": "0.1.4\nfake line", "features": []});
        let line = require(&health, "status").unwrap_err().to_string();
        assert!(!line.contains('\n'), "{line}");
    }

    #[test]
    fn names_follow_the_protocol_form() {
        for good in ["a", "preflight", "status-set", "v2", &"a".repeat(32)] {
            assert!(valid_name(good), "{good}");
        }
        for bad in ["", "A", "1a", "-a", "a_b", "ä", &"a".repeat(33)] {
            assert!(!valid_name(bad), "{bad}");
        }
    }
}
