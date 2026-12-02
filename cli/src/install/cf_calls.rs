//! The Cloudflare API calls of `coor install`, one function for each endpoint: list scripts, upload (PUT scripts/{name}), secrets, workers.dev subdomain, deployments and versions; https://developers.cloudflare.com/api/resources/workers/ (scripts, scripts/secrets, scripts/subdomain, scripts/deployments, scripts/versions, subdomains). The details that are not proved on a real account are in docs/decisions/4-install.md.

use serde_json::{json, Value};

use super::cf_api::{Api, Body, Method};
use crate::credentials::Token;
use crate::error::CoorError;

/// The Worker script of one account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// 32 hexadecimal digits (checked by cf_credentials).
    pub account_id: String,
    /// A checked Worker name (`install::args::is_worker_name`).
    pub script: String,
}

/// The paths of the endpoints. `--dry-run` prints the same paths.
impl Target {
    pub fn scripts_path(&self) -> String {
        format!("/accounts/{}/workers/scripts", self.account_id)
    }

    pub fn script_path(&self) -> String {
        format!("{}/{}", self.scripts_path(), self.script)
    }

    pub fn secrets_path(&self) -> String {
        format!("{}/secrets", self.script_path())
    }

    pub fn script_subdomain_path(&self) -> String {
        format!("{}/subdomain", self.script_path())
    }

    pub fn deployments_path(&self) -> String {
        format!("{}/deployments", self.script_path())
    }

    /// `version_id` must pass `is_version_id`.
    pub fn version_path(&self, version_id: &str) -> String {
        format!("{}/versions/{version_id}", self.script_path())
    }

    pub fn account_subdomain_path(&self) -> String {
        format!("/accounts/{}/workers/subdomain", self.account_id)
    }
}

/// True for a version id that is safe in a URL path: 1 to 64 characters of
/// A-Z a-z 0-9 and `-` (Cloudflare gives a UUID).
pub fn is_version_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// True for a workers.dev subdomain label that is safe in a host name.
fn is_subdomain(label: &str) -> bool {
    (1..=63).contains(&label.len())
        && label
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn bad_answer(what: &str) -> CoorError {
    CoorError::Cloudflare {
        status: 200,
        code: 0,
        message: format!("the answer has no {what}"),
    }
}

/// What the script list says about an existing Worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptInfo {
    /// The tag of the last Durable Object migration of the Worker.
    pub migration_tag: Option<String>,
}

/// Find the Worker in the script list of the account. `None`: the account
/// has no Worker with this name.
/// ASSUMPTION A1 (docs/decisions/4-install.md): each item has `id` (the
/// script name) and, after a migration, `migration_tag`.
pub fn find_script(api: &Api, target: &Target) -> Result<Option<ScriptInfo>, CoorError> {
    let result = api.call(Method::Get, &target.scripts_path(), Body::None)?;
    let list = result.as_array().ok_or_else(|| bad_answer("script list"))?;
    Ok(list
        .iter()
        .find(|item| item.get("id").and_then(Value::as_str) == Some(target.script.as_str()))
        .map(|item| ScriptInfo {
            migration_tag: item
                .get("migration_tag")
                .and_then(Value::as_str)
                .filter(|tag| !tag.is_empty())
                .map(str::to_string),
        }))
}

/// The id of the version that gets the traffic now. `None`: the Worker has
/// no deployment.
/// ASSUMPTION A2: the first item of `deployments` is the active deployment,
/// and its `versions` list has the `version_id` with the largest percentage.
pub fn active_version_id(api: &Api, target: &Target) -> Result<Option<String>, CoorError> {
    let result = api.call(Method::Get, &target.deployments_path(), Body::None)?;
    let deployments = result
        .get("deployments")
        .and_then(Value::as_array)
        .ok_or_else(|| bad_answer("deployments list"))?;
    let Some(active) = deployments.first() else {
        return Ok(None);
    };
    let version = active
        .get("versions")
        .and_then(Value::as_array)
        .and_then(|versions| {
            versions.iter().max_by(|a, b| {
                let share = |v: &Value| v.get("percentage").and_then(Value::as_f64).unwrap_or(0.0);
                share(a).total_cmp(&share(b))
            })
        })
        .and_then(|version| version.get("version_id"))
        .and_then(Value::as_str)
        .filter(|id| is_version_id(id))
        .ok_or_else(|| bad_answer("good version_id in the active deployment"))?;
    Ok(Some(version.to_string()))
}

/// The plain-text bindings (name, text) of one version.
/// ASSUMPTION A3: the version detail has `resources.bindings`, and a
/// plain-text binding there is `{"type": "plain_text", "name", "text"}`.
pub fn version_vars(
    api: &Api,
    target: &Target,
    version_id: &str,
) -> Result<Vec<(String, String)>, CoorError> {
    let result = api.call(Method::Get, &target.version_path(version_id), Body::None)?;
    let bindings = result
        .get("resources")
        .and_then(|resources| resources.get("bindings"))
        .and_then(Value::as_array)
        .ok_or_else(|| bad_answer("resources.bindings of the version"))?;
    Ok(bindings
        .iter()
        .filter(|b| b.get("type").and_then(Value::as_str) == Some("plain_text"))
        .filter_map(|b| {
            Some((
                b.get("name")?.as_str()?.to_string(),
                b.get("text")?.as_str()?.to_string(),
            ))
        })
        .collect())
}

/// Upload the Worker modules with their metadata (multipart form).
pub fn upload(api: &Api, target: &Target, boundary: &str, form: &[u8]) -> Result<(), CoorError> {
    let body = Body::Multipart {
        boundary,
        bytes: form,
    };
    api.call(Method::Put, &target.script_path(), body)
        .map(|_| ())
}

/// Set one Worker secret. The secret text goes only into the request body.
pub fn put_secret(api: &Api, target: &Target, name: &str, secret: &Token) -> Result<(), CoorError> {
    // `authorization()` is the one way out of the `Token` type. If its form
    // changes, the call stops here: an empty secret is never sent.
    let header = secret.authorization();
    let text = header
        .strip_prefix("Bearer ")
        .filter(|text| !text.is_empty())
        .ok_or_else(|| CoorError::Io("cannot read the secret text for the Worker secret".into()))?;
    let payload = json!({"name": name, "text": text, "type": "secret_text"});
    api.call(Method::Put, &target.secrets_path(), Body::Json(&payload))
        .map(|_| ())
}

/// Enable the workers.dev route of the Worker. Preview addresses stay off.
pub fn enable_subdomain(api: &Api, target: &Target) -> Result<(), CoorError> {
    let payload = json!({"enabled": true, "previews_enabled": false});
    api.call(
        Method::Post,
        &target.script_subdomain_path(),
        Body::Json(&payload),
    )
    .map(|_| ())
}

/// The broker address: `https://<script>.<account subdomain>.workers.dev`.
/// The deploy reads it before the upload: an account with no workers.dev
/// subdomain is refused before a call changes the account.
/// ASSUMPTION A4: the account subdomain answer has `subdomain` (one label).
/// An account with no subdomain gives an API error or an answer with no
/// label. The two cases get the same instruction.
pub fn broker_url(api: &Api, target: &Target) -> Result<String, CoorError> {
    let no_subdomain = |detail: String| {
        CoorError::Config(format!(
            "the account has no workers.dev subdomain ({detail}). Open 'Workers & Pages' in the Cloudflare dashboard one time, then run the command again. Nothing was changed"
        ))
    };
    let result = match api.call(Method::Get, &target.account_subdomain_path(), Body::None) {
        Ok(result) => result,
        // The token or the account is wrong: this is not a subdomain problem.
        Err(
            err @ CoorError::Cloudflare {
                status: 401 | 403, ..
            },
        ) => return Err(err),
        Err(CoorError::Cloudflare {
            status: status @ 400..=499,
            code,
            ..
        }) => return Err(no_subdomain(format!("HTTP {status}, code {code}"))),
        Err(err) => return Err(err),
    };
    let label = result
        .get("subdomain")
        .and_then(Value::as_str)
        .filter(|label| is_subdomain(label))
        .ok_or_else(|| no_subdomain("the answer has no good subdomain label".into()))?;
    crate::url_check::checked_url(format!("https://{}.{label}.workers.dev", target.script))
}

/// Give all traffic to one version (the rollback).
/// ASSUMPTION A5: the body is `{"strategy": "percentage", "versions":
/// [{"version_id", "percentage": 100}]}` with an optional message.
pub fn activate_version(
    api: &Api,
    target: &Target,
    version_id: &str,
    message: &str,
) -> Result<(), CoorError> {
    let payload = json!({
        "strategy": "percentage",
        "versions": [{"version_id": version_id, "percentage": 100}],
        "annotations": {"workers/message": message},
    });
    api.call(
        Method::Post,
        &target.deployments_path(),
        Body::Json(&payload),
    )
    .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_paths_follow_the_api_reference() {
        let target = Target {
            account_id: "0123456789abcdef0123456789abcdef".into(),
            script: "coor-broker".into(),
        };
        let scripts = "/accounts/0123456789abcdef0123456789abcdef/workers/scripts";
        assert_eq!(target.scripts_path(), scripts);
        assert_eq!(target.script_path(), format!("{scripts}/coor-broker"));
        assert_eq!(
            target.secrets_path(),
            format!("{scripts}/coor-broker/secrets")
        );
        assert_eq!(
            target.script_subdomain_path(),
            format!("{scripts}/coor-broker/subdomain")
        );
        assert_eq!(
            target.deployments_path(),
            format!("{scripts}/coor-broker/deployments")
        );
        assert_eq!(
            target.version_path("a-1"),
            format!("{scripts}/coor-broker/versions/a-1")
        );
        assert_eq!(
            target.account_subdomain_path(),
            "/accounts/0123456789abcdef0123456789abcdef/workers/subdomain"
        );
    }

    #[test]
    fn ids_and_labels_are_checked() {
        assert!(is_version_id("bcf48806-b317-4351-9ee7-36e7d557d4de"));
        for bad in ["", "a/b", "../x", "a?b", "a b", &"a".repeat(65)[..]] {
            assert!(!is_version_id(bad), "{bad}");
        }
        assert!(is_subdomain("my-team"));
        assert!(!is_subdomain("a.b"));
        assert!(!is_subdomain("a/b"));
        assert!(!is_subdomain(""));
    }
}
