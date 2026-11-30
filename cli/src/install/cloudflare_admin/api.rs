//! Cloudflare account discovery, token lifecycle and Worker removal for issue #40; https://developers.cloudflare.com/fundamentals/api/how-to/create-via-api/ and https://developers.cloudflare.com/api/.

use serde_json::json;

use super::super::cf_api::{Api, Body, Method};
use super::super::cf_calls::{self, Target};
use super::super::cf_credentials::is_account_id;
use crate::credentials::Token;
use crate::error::CoorError;

// https://developers.cloudflare.com/api/resources/accounts/methods/list/
pub const ACCOUNTS: &str = "/accounts";

fn accounts_path(page: u32) -> String {
    format!("{ACCOUNTS}?page={page}&per_page=50")
}

// https://developers.cloudflare.com/api/resources/user/subresources/tokens/
pub const TOKENS: &str = "/user/tokens";
pub const GROUPS: &str = "/user/tokens/permission_groups";
pub const VERIFY: &str = "/user/tokens/verify";

pub fn token_path(id: &str) -> String {
    format!("{TOKENS}/{id}")
}

// https://developers.cloudflare.com/workers/authorization/durable-objects/
pub const DEPLOY_SCOPE: &str = "Workers Scripts Write";
pub const BOOTSTRAP_SCOPE: &str = "API Tokens Write";

const ACCOUNT_SCOPE: &str = "com.cloudflare.api.account";

fn bad_answer(field: &str) -> CoorError {
    CoorError::Cloudflare {
        status: 200,
        code: 0,
        message: format!("invalid {field} in the Cloudflare reply"),
    }
}

// Cloudflare can echo a different credential than the one sent in the request.
pub fn safe_error(err: CoorError, operation: &str) -> CoorError {
    match err {
        CoorError::Cloudflare { status, code, .. } => CoorError::Cloudflare {
            status,
            code,
            message: operation.into(),
        },
        CoorError::Transport(_) => CoorError::Transport(operation.into()),
        err => err,
    }
}

pub fn discover(api: &Api, name: Option<&str>) -> Result<String, CoorError> {
    let mut found = None;
    for page in 1..=1000 {
        let result = api.call(Method::Get, &accounts_path(page), Body::None)
            .map_err(|err| safe_error(err, "cannot list accounts; supply account_id in cloudflare.json if discovery is unavailable"))?;
        let list = result
            .as_array()
            .ok_or_else(|| bad_answer("account list"))?;
        for account in list {
            let label = account["name"]
                .as_str()
                .ok_or_else(|| bad_answer("account name"))?;
            let id = account["id"]
                .as_str()
                .filter(|id| is_account_id(id))
                .ok_or_else(|| bad_answer("account id"))?;
            if name.is_none_or(|wanted| label == wanted) {
                if found.is_some() {
                    return Err(CoorError::Config("more than one Cloudflare account matches; set account_id or select an exact account name".into()));
                }
                found = Some(id.to_ascii_lowercase());
            }
        }
        if list.len() < 50 {
            return found.ok_or_else(|| CoorError::Config("no Cloudflare account matches".into()));
        }
    }
    Err(CoorError::Config(
        "too many Cloudflare account pages; set account_id".into(),
    ))
}

pub fn verify(api: &Api) -> Result<(String, Option<String>), CoorError> {
    let result = api
        .call(Method::Get, VERIFY, Body::None)
        .map_err(|err| safe_error(err, "cannot verify the credential"))?;
    let id = result["id"]
        .as_str()
        .filter(|id| is_account_id(id))
        .ok_or_else(|| bad_answer("token id"))?;
    if result["status"] != "active" {
        return Err(CoorError::Config(
            "Cloudflare reports an inactive token".into(),
        ));
    }
    let expiry = result["expires_on"]
        .as_str()
        .filter(|date| super::super::clock::is_utc_text(date));
    Ok((id.to_owned(), expiry.map(str::to_owned)))
}

pub struct Created {
    pub id: String,
    pub value: String,
}

pub fn create(
    api: &Api,
    account: &str,
    name: &str,
    expires_on: &str,
) -> Result<Created, CoorError> {
    let result = api
        .call(Method::Get, GROUPS, Body::None)
        .map_err(|err| safe_error(err, "cannot list token permission groups"))?;
    let groups = result
        .as_array()
        .ok_or_else(|| bad_answer("permission group list"))?;
    let mut matches = groups.iter().filter(|group| {
        group["name"] == DEPLOY_SCOPE
            && group["scopes"]
                .as_array()
                .is_some_and(|scopes| scopes.iter().any(|s| s == ACCOUNT_SCOPE))
    });
    let id = matches
        .next()
        .and_then(|group| group["id"].as_str())
        .filter(|id| is_account_id(id))
        .ok_or_else(|| bad_answer("Workers Scripts Write permission group"))?;
    if matches.next().is_some() {
        return Err(bad_answer(
            "duplicate Workers Scripts Write permission group",
        ));
    }
    let payload = json!({
        "name": name,
        "expires_on": expires_on,
        "policies": [{
            "effect": "allow",
            "permission_groups": [{"id": id}],
            "resources": {format!("{ACCOUNT_SCOPE}.{account}"): "*"}
        }]
    });
    let result = api.call(Method::Post, TOKENS, Body::Json(&payload))
        .map_err(|err| safe_error(err, "cannot confirm token creation; check Cloudflare for an unused token before retrying"))?;
    let id = result["id"]
        .as_str()
        .filter(|id| is_account_id(id))
        .ok_or_else(|| bad_answer("new token id"))?;
    let Some(value) = result["value"]
        .as_str()
        .filter(|value| Token::new(value).is_some())
    else {
        revoke(api, id)?;
        return Err(bad_answer("new token value"));
    };
    Ok(Created {
        id: id.to_owned(),
        value: value.to_owned(),
    })
}

pub fn revoke(api: &Api, id: &str) -> Result<(), CoorError> {
    match api.call(Method::Delete, &token_path(id), Body::None) {
        Ok(_) | Err(CoorError::Cloudflare { status: 404, .. }) => Ok(()),
        Err(err) => Err(safe_error(
            err,
            "cannot revoke the token; retry the command",
        )),
    }
}

// https://developers.cloudflare.com/api/resources/workers/subresources/scripts/methods/delete/
pub fn delete_worker(api: &Api, target: &Target) -> Result<(), CoorError> {
    api.call(Method::Delete, &target.script_path(), Body::None)
        .map(|_| ())
        .map_err(|err| safe_error(err, "cannot delete the Worker"))
}

pub fn deployed_version(api: &Api, target: &Target) -> Result<Option<String>, CoorError> {
    let version = (|| {
        if cf_calls::find_script(api, target)?.is_none() {
            return Ok(None);
        }
        let Some(id) = cf_calls::active_version_id(api, target)? else {
            return Ok(None);
        };
        Ok(cf_calls::version_vars(api, target, &id)?
            .into_iter()
            .find_map(|(name, value)| {
                (name == super::super::bundle::VERSION_VAR
                    && super::super::version::parse(&value).is_some())
                .then_some(value)
            }))
    })();
    version.map_err(|err| safe_error(err, "cannot read the deployed version"))
}
