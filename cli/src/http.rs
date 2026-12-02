//! HTTPS calls to the broker: send one message, replay the log, the lease routes and the token routes; routes and error form from docs/protocol.md (sections 1, 5 to 8, 11 and 13).

use std::time::Duration;

use serde_json::{json, Value};

use crate::channel::Channel;
use crate::credentials::Token;
use crate::endpoint::Endpoint;
use crate::error::CoorError;
use crate::message::MAX_SEQ;
use crate::PROTOCOL_VERSION;

pub const PROTOCOL_HEADER: &str = "coor-protocol";

pub fn check_protocol(protocol: &Value) -> Result<(), CoorError> {
    match protocol.as_u64() {
        Some(version) if version == u64::from(PROTOCOL_VERSION) => Ok(()),
        Some(version) => Err(CoorError::Version(format!(
            "broker protocol {version} differs from CLI protocol {PROTOCOL_VERSION}"
        ))),
        None => Err(CoorError::Version(
            "the broker response has no valid protocol version".into(),
        )),
    }
}

pub fn compatible_health(endpoint: &Endpoint) -> Result<Value, CoorError> {
    let value = health(endpoint)?;
    if value["ok"].as_bool() != Some(true) || value["service"].as_str() != Some("coor") {
        return Err(CoorError::Version(
            "the health response does not identify a healthy coor broker".into(),
        ));
    }
    let supports_client = value["protocols"].as_array().is_some_and(|versions| {
        versions
            .iter()
            .any(|version| version.as_u64() == Some(u64::from(PROTOCOL_VERSION)))
    });
    if !supports_client {
        check_protocol(&value["protocol"])?;
    }
    Ok(value)
}

/// The largest answer body that the client reads.
const MAX_ANSWER_BYTES: u64 = 8 * 1024 * 1024;
/// The limit of one HTTP call.
const CALL_TIMEOUT: Duration = Duration::from_secs(30);

/// A generic client name. It holds no user or project detail.
pub fn user_agent() -> String {
    format!("coor/{}", env!("CARGO_PKG_VERSION"))
}

pub(crate) fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(CALL_TIMEOUT))
        .max_redirects(0)
        .max_redirects_will_error(false)
        .http_status_as_error(false)
        .proxy(None)
        .user_agent(user_agent())
        .build()
        .into()
}

/// Check the public health route without sending a credential.
pub fn health(endpoint: &Endpoint) -> Result<Value, CoorError> {
    let transport =
        |_| CoorError::BrokerUnreachable("cannot read the broker health response".into());
    let mut answer = agent()
        .get(endpoint.health_url())
        .call()
        .map_err(transport)?;
    if answer.status() != 200 {
        return Err(CoorError::BrokerUnreachable(format!(
            "broker health returned HTTP {}",
            answer.status().as_u16()
        )));
    }
    let text = answer
        .body_mut()
        .with_config()
        .limit(8192)
        .read_to_string()
        .map_err(transport)?;
    serde_json::from_str(&text)
        .map_err(|_| CoorError::Protocol("the health response is not JSON".into()))
}

/// One page of the log from the replay route.
#[derive(Debug, Clone, PartialEq)]
pub struct ReplayPage {
    pub messages: Vec<Value>,
    /// The newest sequence number of the channel. 0 for an empty log.
    pub last_seq: u64,
    /// Earliest unread direct message, if the broker supports inboxes.
    pub inbox_after: Option<u64>,
    /// The first and last sequence numbers that the broker deleted, if the
    /// request asked for them.
    pub gap: Option<(u64, u64)>,
}

/// The HTTPS client of one channel.
pub struct Client {
    agent: ureq::Agent,
    endpoint: Endpoint,
    channel: Channel,
    token: Token,
}

impl Client {
    /// Make a client. It follows no redirect and uses no proxy, so the
    /// `Authorization` header goes only to the configured host.
    pub fn new(endpoint: &Endpoint, channel: &Channel, token: &Token) -> Client {
        Client {
            agent: agent(),
            endpoint: endpoint.clone(),
            channel: channel.clone(),
            token: token.clone(),
        }
    }

    /// The URL of a channel route. A URL that holds a token is refused before
    /// the request: a request line goes into the logs of each proxy and of the
    /// broker host (NeoTech/agent-swarm#154).
    fn url(&self, tail: &str) -> Result<String, CoorError> {
        check_url_text(tail)?;
        Ok(self.endpoint.http_url(&self.channel, tail))
    }

    fn transport(&self, err: &ureq::Error) -> CoorError {
        CoorError::BrokerUnreachable(self.token.scrub(&err.to_string()))
    }

    fn finish(
        &self,
        answer: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    ) -> Result<Value, CoorError> {
        let mut answer = answer.map_err(|err| self.transport(&err))?;
        let status = answer.status().as_u16();
        let text = answer
            .body_mut()
            .with_config()
            .limit(MAX_ANSWER_BYTES)
            .read_to_string()
            .map_err(|err| self.transport(&err))?;
        if (200..300).contains(&status) {
            return serde_json::from_str(&text).map_err(|_| {
                CoorError::Protocol(format!("the answer (HTTP {status}) is not JSON"))
            });
        }
        Err(refusal(status, &text, &self.token))
    }

    /// Post one message. The broker answers with the stored message. A plain
    /// message has no `notify` field, so an older broker still accepts it.
    pub fn post_message(
        &self,
        to: &str,
        body: &str,
        nonce: &str,
        notify: bool,
    ) -> Result<Value, CoorError> {
        let mut payload = json!({"to": to, "kind": "msg", "body": body, "nonce": nonce});
        if notify {
            payload["notify"] = Value::Bool(true);
        }
        self.post_json("messages", &payload)
    }

    /// POST a JSON body to a route of the channel (a lease take, a heartbeat, a token issue or revoke).
    pub fn post_json(&self, tail: &str, payload: &Value) -> Result<Value, CoorError> {
        let answer = self
            .agent
            .post(self.url(tail)?)
            .header(PROTOCOL_HEADER, PROTOCOL_VERSION.to_string())
            .header("Authorization", self.token.authorization())
            .header("Content-Type", "application/json")
            .send(payload.to_string().as_str());
        self.finish(answer)
    }

    /// PUT a JSON body to a channel configuration route.
    pub fn put_json(&self, tail: &str, payload: &Value) -> Result<Value, CoorError> {
        self.finish(
            self.agent
                .put(self.url(tail)?)
                .header(PROTOCOL_HEADER, PROTOCOL_VERSION.to_string())
                .header("Authorization", self.token.authorization())
                .header("Content-Type", "application/json")
                .send(payload.to_string().as_str()),
        )
    }

    /// GET a route of the channel that takes no query (the lease list, the token list).
    pub fn get_json(&self, tail: &str) -> Result<Value, CoorError> {
        let answer = self
            .agent
            .get(self.url(tail)?)
            .header(PROTOCOL_HEADER, PROTOCOL_VERSION.to_string())
            .header("Authorization", self.token.authorization())
            .call();
        self.finish(answer)
    }

    /// DELETE a route of the channel (a lease release).
    pub fn delete_json(&self, tail: &str) -> Result<Value, CoorError> {
        let answer = self
            .agent
            .delete(self.url(tail)?)
            .header(PROTOCOL_HEADER, PROTOCOL_VERSION.to_string())
            .header("Authorization", self.token.authorization())
            .call();
        self.finish(answer)
    }

    /// Get the messages after `after`, at most `limit`.
    pub fn replay(&self, after: u64, limit: u32) -> Result<ReplayPage, CoorError> {
        let url = format!(
            "{}?after={after}&limit={limit}",
            self.endpoint.http_url(&self.channel, "messages")
        );
        let answer = self
            .agent
            .get(&url)
            .header(PROTOCOL_HEADER, PROTOCOL_VERSION.to_string())
            .header("Authorization", self.token.authorization())
            .call();
        parse_page(&self.finish(answer)?)
    }
}

/// Refuse a URL part that holds a token form. A lease key and a reason go
/// into a URL; the broker would revoke a live token there (#154).
pub fn check_url_text(text: &str) -> Result<(), CoorError> {
    if crate::message::contains_token(text) {
        return Err(CoorError::Usage(
            "the request would put a token in a URL: a token must never be in a lease key or a reason".into(),
        ));
    }
    Ok(())
}

/// Read one replay answer (docs/protocol.md, section 5).
pub fn parse_page(value: &Value) -> Result<ReplayPage, CoorError> {
    let messages = match value.get("messages") {
        Some(Value::Array(list)) => list.clone(),
        _ => {
            return Err(CoorError::Protocol(
                "the replay answer has no 'messages' list".into(),
            ))
        }
    };
    // The field is always there (0 for an empty log). A guess of 0 for
    // a missing field would make a first run print the whole log.
    let last_seq = value
        .get("last_seq")
        .and_then(Value::as_u64)
        .filter(|seq| *seq <= MAX_SEQ)
        .ok_or_else(|| {
            CoorError::Protocol("the replay answer has no whole number 'last_seq'".into())
        })?;
    let gap = value
        .get("gap")
        .and_then(|gap| Some((gap.get("from")?.as_u64()?, gap.get("to")?.as_u64()?)));
    Ok(ReplayPage {
        messages,
        last_seq,
        inbox_after: value
            .get("inbox_after")
            .and_then(Value::as_u64)
            .filter(|seq| *seq <= last_seq),
        gap,
    })
}

/// Turn an error answer into `CoorError::Refused`. The broker text is
/// scrubbed of the token before it is kept.
pub fn refusal(status: u16, body: &str, token: &Token) -> CoorError {
    let parsed: Option<Value> = serde_json::from_str(body).ok();
    let error = parsed.as_ref().and_then(|v| v.get("error"));
    let field = |key: &str| {
        error
            .and_then(|e| e.get(key))
            .and_then(Value::as_str)
            .map(|text| token.scrub(text))
    };
    let code = field("code").unwrap_or_else(|| "unknown".into());
    if status == 400 && code == "unsupported_protocol" {
        return CoorError::Version(format!(
            "the broker does not support CLI protocol {PROTOCOL_VERSION}"
        ));
    }
    CoorError::Refused {
        status,
        code,
        message: field("message").unwrap_or_else(|| "no error text in the answer".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_url_with_a_token_is_refused_before_any_request() {
        let coor = format!("coor1.{}.{}", "0123456789abcdef", "A".repeat(43));
        let github = format!("gho_{}", "a1".repeat(18));
        for token in [&coor, &github] {
            let tail = format!("leases/issue%3A7?reason=pasted%20{token}");
            let err = check_url_text(&tail).unwrap_err();
            assert_eq!(err.exit_code(), 2);
            assert!(!err.to_string().contains(token.as_str()));
        }
        assert!(check_url_text("leases/issue%3A7?reason=stale%20claim").is_ok());
        // The client refuses it: no request leaves the machine (port 9 has no broker).
        let endpoint = Endpoint::parse("http://127.0.0.1:9").unwrap();
        let channel = Channel::parse("NeoTech/Camcraft").unwrap();
        let client = Client::new(&endpoint, &channel, &Token::new("t").unwrap());
        let tail = format!("leases/issue%3A7?reason={coor}");
        assert_eq!(client.delete_json(&tail).unwrap_err().exit_code(), 2);
    }

    #[test]
    fn refusal_reads_the_protocol_error_form() {
        let token = Token::new("secret-value-1").unwrap();
        let err = refusal(
            401,
            r#"{"error":{"code":"unauthorized","message":"bad token secret-value-1"}}"#,
            &token,
        );
        assert_eq!(
            err,
            CoorError::Refused {
                status: 401,
                code: "unauthorized".into(),
                message: "bad token <token>".into()
            }
        );
        assert!(!err.to_string().contains("secret-value-1"));
    }

    #[test]
    fn a_replay_answer_without_last_seq_is_bad_broker_data() {
        let page = parse_page(&json!({"messages": [], "first_seq": 1, "last_seq": 0})).unwrap();
        assert_eq!((page.last_seq, page.messages.len(), page.gap), (0, 0, None));
        let page = parse_page(
            &json!({"messages": [{"seq": 9}], "last_seq": 9, "gap": {"from": 1, "to": 8}}),
        )
        .unwrap();
        assert_eq!((page.last_seq, page.gap), (9, Some((1, 8))));
        for bad in [
            json!({"messages": []}),
            json!({"messages": [], "last_seq": null}),
            json!({"messages": [], "last_seq": "4"}),
            json!({"messages": [], "last_seq": -1}),
            json!({"messages": [], "last_seq": 9_007_199_254_740_992u64}),
            json!({"last_seq": 4}),
        ] {
            let err = parse_page(&bad).unwrap_err();
            assert!(matches!(err, CoorError::Protocol(_)), "{bad}: {err:?}");
        }
    }

    #[test]
    fn refusal_of_a_body_that_is_not_json() {
        let token = Token::new("t").unwrap();
        let err = refusal(502, "<html>bad gateway</html>", &token);
        assert!(
            matches!(err, CoorError::Refused { status: 502, ref code, .. } if code == "unknown")
        );
        assert!(err.is_transient());
    }
}
