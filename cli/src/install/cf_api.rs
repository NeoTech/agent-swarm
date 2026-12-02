//! HTTPS transport to the Cloudflare REST API (v4) for `coor install`: Bearer token, the answer envelope {success, errors, result}; https://developers.cloudflare.com/fundamentals/api/how-to/make-api-calls/ and https://developers.cloudflare.com/api/.

use std::time::Duration;

use serde_json::Value;

use crate::credentials::Token;
use crate::error::CoorError;
use crate::http::user_agent;

/// The address of the Cloudflare API.
pub const DEFAULT_API_URL: &str = "https://api.cloudflare.com/client/v4";
/// Environment variable for a different API address. Only a loopback
/// address is accepted (`base_url`). It is for tests with a local mock.
pub const ENV_API_URL: &str = "COOR_CF_API_URL";
/// The largest answer body that the client reads.
const MAX_ANSWER_BYTES: u64 = 8 * 1024 * 1024;
/// The limit of one API call. An upload of the Worker modules is small.
const CALL_TIMEOUT: Duration = Duration::from_secs(60);

/// The HTTP methods that the installer uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Put,
    Post,
    Delete,
}

impl Method {
    pub fn word(self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Put => "PUT",
            Method::Post => "POST",
            Method::Delete => "DELETE",
        }
    }
}

/// True for `http://<loopback host>:<port>` with an optional path. The
/// authority is compared as a whole, so a text such as
/// `http://127.0.0.1:1@host.example` is refused.
fn is_loopback_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("http://") else {
        return false;
    };
    let (authority, path) = match rest.split_once('/') {
        Some((authority, path)) => (authority, path),
        None => (rest, ""),
    };
    let port_ok = |port: &str| {
        !port.is_empty() && port.len() <= 5 && port.bytes().all(|b| b.is_ascii_digit())
    };
    let host_ok = ["127.0.0.1:", "localhost:", "[::1]:"]
        .iter()
        .any(|host| authority.strip_prefix(host).is_some_and(port_ok));
    host_ok
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.'))
}

/// The API address: Cloudflare, or the loopback address of `COOR_CF_API_URL`.
/// The Cloudflare token goes to no other host.
pub fn base_url(env: &dyn Fn(&str) -> Option<String>) -> Result<String, CoorError> {
    match env(ENV_API_URL).filter(|url| !url.is_empty()) {
        None => Ok(DEFAULT_API_URL.to_string()),
        Some(url) if is_loopback_url(&url) => Ok(url.trim_end_matches('/').to_string()),
        Some(_) => Err(CoorError::Config(format!(
            "{ENV_API_URL} is refused: it is for tests, and only http://127.0.0.1:<port>, http://localhost:<port> or http://[::1]:<port> is permitted. Remove it to use the Cloudflare API"
        ))),
    }
}

/// The body of one call.
pub enum Body<'a> {
    None,
    Json(&'a Value),
    /// A `multipart/form-data` body with its boundary.
    Multipart {
        boundary: &'a str,
        bytes: &'a [u8],
    },
}

/// The client of the Cloudflare API for one token.
pub struct Api {
    agent: ureq::Agent,
    base: String,
    token: Token,
}

impl Api {
    /// Make a client. It follows no redirect and uses no proxy, so the
    /// `Authorization` header goes only to the API host.
    pub fn new(base: &str, token: &Token) -> Api {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(CALL_TIMEOUT))
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .proxy(None)
            .user_agent(user_agent())
            .build()
            .into();
        Api {
            agent,
            base: base.to_string(),
            token: token.clone(),
        }
    }

    fn transport(&self, err: &ureq::Error) -> CoorError {
        CoorError::Transport(self.token.scrub(&err.to_string()))
    }

    /// Make one call and return the envelope result. A successful empty
    /// deletion has a null result. The token goes into the Authorization header.
    pub fn call(&self, method: Method, path: &str, body: Body<'_>) -> Result<Value, CoorError> {
        let url = crate::url_check::checked_url(format!("{}{path}", self.base))?;
        let auth = self.token.authorization();
        let answer = match (method, body) {
            (Method::Get, _) => self.agent.get(&url).header("Authorization", auth).call(),
            (Method::Delete, _) => self.agent.delete(&url).header("Authorization", auth).call(),
            (method, body) => {
                let request = match method {
                    Method::Put => self.agent.put(&url),
                    _ => self.agent.post(&url),
                }
                .header("Authorization", auth);
                match body {
                    Body::Json(value) => request
                        .header("Content-Type", "application/json")
                        .send(value.to_string().as_str()),
                    Body::Multipart { boundary, bytes } => request
                        .header(
                            "Content-Type",
                            format!("multipart/form-data; boundary={boundary}"),
                        )
                        .send(bytes),
                    Body::None => request.send_empty(),
                }
            }
        };
        let mut answer = answer.map_err(|err| self.transport(&err))?;
        let status = answer.status().as_u16();
        if status == 204 && method == Method::Delete {
            return Ok(Value::Null);
        }
        let text = answer
            .body_mut()
            .with_config()
            .limit(MAX_ANSWER_BYTES)
            .read_to_string()
            .map_err(|err| self.transport(&err))?;
        if (200..300).contains(&status) && method == Method::Delete && text.trim().is_empty() {
            return Ok(Value::Null);
        }
        read_envelope(status, &text, &self.token)
    }
}

/// Read one answer of the API. Each answer is `{"success": bool, "errors":
/// [{"code", "message"}], "result": ...}`. An error text from the API is
/// scrubbed of the token before it is kept.
pub fn read_envelope(status: u16, text: &str, token: &Token) -> Result<Value, CoorError> {
    let parsed: Option<Value> = serde_json::from_str(text).ok();
    let success = parsed
        .as_ref()
        .and_then(|v| v.get("success"))
        .and_then(Value::as_bool);
    if (200..300).contains(&status) && success == Some(true) {
        return Ok(parsed
            .and_then(|mut v| v.get_mut("result").map(Value::take))
            .unwrap_or(Value::Null));
    }
    let first = parsed
        .as_ref()
        .and_then(|v| v.get("errors"))
        .and_then(Value::as_array)
        .and_then(|errors| errors.first());
    let code = first
        .and_then(|e| e.get("code"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let message = match first.and_then(|e| e.get("message")).and_then(Value::as_str) {
        Some(message) => token.scrub(message),
        None if parsed.is_none() => "the answer is not JSON".to_string(),
        None => "no error text in the answer".to_string(),
    };
    Err(CoorError::Cloudflare {
        status,
        code,
        message,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn env_of(value: Option<&str>) -> impl Fn(&str) -> Option<String> + '_ {
        move |key: &str| {
            (key == ENV_API_URL)
                .then(|| value.map(str::to_string))
                .flatten()
        }
    }

    #[test]
    fn the_api_address_is_cloudflare_or_a_loopback_address() {
        assert_eq!(base_url(&env_of(None)).unwrap(), DEFAULT_API_URL);
        assert_eq!(base_url(&env_of(Some(""))).unwrap(), DEFAULT_API_URL);
        for good in [
            "http://127.0.0.1:8787/client/v4",
            "http://localhost:1",
            "http://[::1]:65535/",
        ] {
            assert!(base_url(&env_of(Some(good))).is_ok(), "{good}");
        }
        assert_eq!(
            base_url(&env_of(Some("http://127.0.0.1:9/client/v4/"))).unwrap(),
            "http://127.0.0.1:9/client/v4"
        );
        for bad in [
            "https://api.example.com/client/v4",
            "http://example.com:80",
            "http://127.0.0.1",
            "http://127.0.0.1:80@example.com/",
            "http://127.0.0.1:80.example.com/",
            "http://localhost.example.com:80/",
            "http://127.0.0.1:80/a?b=c",
            "http://127.0.0.1:80/a#b",
            "http://127.0.0.1:/a",
            "http://user@127.0.0.1:80/",
            "127.0.0.1:80",
        ] {
            let err = base_url(&env_of(Some(bad))).unwrap_err();
            assert_eq!(err.exit_code(), 2, "{bad}");
            assert!(!err.to_string().contains("example.com"), "{err}");
        }
    }

    #[test]
    fn the_envelope_gives_the_result_or_a_scrubbed_error() {
        let token = Token::new("FAKE-cf-unit-token-0002").unwrap();
        let ok = json!({"success": true, "errors": [], "result": {"id": "a"}}).to_string();
        assert_eq!(read_envelope(200, &ok, &token).unwrap(), json!({"id": "a"}));
        let no_result = json!({"success": true}).to_string();
        assert_eq!(read_envelope(200, &no_result, &token).unwrap(), Value::Null);
        let refused = json!({"success": false, "errors": [{"code": 10000, "message": "Authentication error for FAKE-cf-unit-token-0002"}]}).to_string();
        let err = read_envelope(403, &refused, &token).unwrap_err();
        assert_eq!(
            err,
            CoorError::Cloudflare {
                status: 403,
                code: 10000,
                message: "Authentication error for <token>".into()
            }
        );
        assert!(!err.to_string().contains("FAKE"));
        assert!(err.to_string().contains("HTTP 403, code 10000"), "{err}");
        // A 2xx answer that does not say success is not a success.
        assert!(read_envelope(200, &json!({"result": 1}).to_string(), &token).is_err());
        assert!(read_envelope(200, &json!({"success": false}).to_string(), &token).is_err());
        let err = read_envelope(502, "<html>bad gateway</html>", &token).unwrap_err();
        assert!(matches!(
            err,
            CoorError::Cloudflare {
                status: 502,
                code: 0,
                ..
            }
        ));
        assert!(err.is_transient());
        assert!(!read_envelope(404, &ok, &token).unwrap_err().is_transient());
    }
}
