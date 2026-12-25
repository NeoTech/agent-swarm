//! Worker address parsing and the route URLs of docs/protocol.md ("Transport"); URI syntax from RFC 3986.

use std::net::IpAddr;

use tungstenite::http::Uri;

use crate::channel::Channel;
use crate::error::CoorError;

/// A validated broker address, for example `https://coor.example.workers.dev`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    tls: bool,
    /// Host for the TCP connection and the TLS name (no brackets).
    host: String,
    port: u16,
    /// `host[:port]` as it goes into a URL (an IPv6 address has brackets).
    authority: String,
    /// Path prefix without a trailing `/`. Empty for the root.
    prefix: String,
}

/// The address that `localhost` means for an `http://` address.
const PLAIN_LOCALHOST: &str = "127.0.0.1";

fn bad(text: &str) -> CoorError {
    CoorError::Config(format!("bad worker_url: {text}"))
}

impl Endpoint {
    /// Parse a Worker address. `https://` is the rule. `http://` is permitted
    /// only for a loopback host, because the token would go in clear text.
    /// With `http://`, the name `localhost` becomes the address 127.0.0.1:
    /// no name lookup can send the clear-text token to a different machine.
    pub fn parse(url: &str) -> Result<Endpoint, CoorError> {
        let url = url.trim();
        if url.is_empty() {
            return Err(bad("the address is empty"));
        }
        let uri: Uri = url
            .parse()
            .map_err(|_| bad("it is not a URL of the form https://host[:port]"))?;
        let tls = match uri.scheme_str() {
            Some("https") => true,
            Some("http") => false,
            _ => return Err(bad("the scheme must be https (http only for localhost)")),
        };
        let authority = uri
            .authority()
            .ok_or_else(|| bad("the address has no host"))?
            .as_str();
        if authority.contains('@') {
            return Err(bad(
                "a user or password in the address is not permitted; the token goes in the credentials file",
            ));
        }
        let host = uri
            .host()
            .map(|h| h.trim_start_matches('[').trim_end_matches(']').to_string())
            .filter(|h| !h.is_empty())
            .ok_or_else(|| bad("the address has no host"))?;
        if uri.query().is_some() || url.contains('#') {
            return Err(bad("a query or a fragment is not permitted"));
        }
        if !tls && !is_loopback(&host) {
            return Err(bad(
                "http is permitted only for localhost; use https so that the token is not sent in clear text",
            ));
        }
        let port = uri.port_u16().unwrap_or(if tls { 443 } else { 80 });
        if port == 0 {
            return Err(bad("the port must not be 0"));
        }
        let prefix = uri.path().trim_end_matches('/').to_string();
        let mut authority = authority.to_string();
        let mut host = host;
        if !tls && host.parse::<IpAddr>().is_err() {
            // Only `localhost` gets here (see `is_loopback`). The system
            // resolver is not asked: a hosts file can give a different
            // machine for the name.
            host = PLAIN_LOCALHOST.to_string();
            authority = match uri.port_u16() {
                Some(port) => format!("{PLAIN_LOCALHOST}:{port}"),
                None => PLAIN_LOCALHOST.to_string(),
            };
        }
        Ok(Endpoint {
            tls,
            host,
            port,
            authority,
            prefix,
        })
    }

    /// True for `https`.
    pub fn tls(&self) -> bool {
        self.tls
    }

    /// The host name or address for the TCP connection.
    pub fn host(&self) -> &str {
        &self.host
    }

    /// The TCP port.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// True when both addresses are the same broker: a default port and the
    /// case of the host name make no difference.
    pub fn same_broker(&self, other: &Endpoint) -> bool {
        (self.tls, self.port, &self.prefix) == (other.tls, other.port, &other.prefix)
            && self.host.eq_ignore_ascii_case(&other.host)
    }

    /// The address in the form that [`Endpoint::parse`] reads.
    pub fn base_url(&self) -> Result<String, CoorError> {
        let scheme = if self.tls { "https" } else { "http" };
        Self::checked(format!("{scheme}://{}{}", self.authority, self.prefix))
    }

    /// The one builder of a broker URL. Each request path (a channel route,
    /// the health route, the stream) gets its URL here, and the URL is
    /// refused before any request when it holds a token form: a request line
    /// goes into the logs of each proxy and of the broker host
    /// (NeoTech/agent-swarm#154, #244). The check reads the full URL: the
    /// endpoint, the channel, the tail and the query.
    fn checked(url: String) -> Result<String, CoorError> {
        crate::url_check::checked_url(url)
    }

    fn route(&self, scheme: &str, channel: &Channel, tail: &str) -> Result<String, CoorError> {
        Self::checked(format!(
            "{scheme}://{}{}/v1/channels/{}/{tail}",
            self.authority,
            self.prefix,
            channel.as_str()
        ))
    }

    /// The URL of the public broker health route.
    pub fn health_url(&self) -> Result<String, CoorError> {
        let scheme = if self.tls { "https" } else { "http" };
        Self::checked(format!(
            "{scheme}://{}{}/health",
            self.authority, self.prefix
        ))
    }

    /// The URL of an HTTPS route of the channel, for example `messages` or
    /// `messages?after=4&limit=100`.
    pub fn http_url(&self, channel: &Channel, tail: &str) -> Result<String, CoorError> {
        self.route(if self.tls { "https" } else { "http" }, channel, tail)
    }

    /// The WebSocket URL of the channel stream.
    pub fn stream_url(&self, channel: &Channel) -> Result<String, CoorError> {
        self.route(if self.tls { "wss" } else { "ws" }, channel, "stream")
    }
}

fn is_loopback(host: &str) -> bool {
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    host.parse::<IpAddr>()
        .map(|ip| ip.is_loopback())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn channel() -> Channel {
        Channel::parse("NeoTech/Camcraft").unwrap()
    }

    #[test]
    fn each_route_refuses_a_token_in_its_url() {
        // One builder for each request path: a token form anywhere in the URL,
        // also percent-encoded, is refused before any request (#244).
        let coor = format!("coor1.{}.{}", "0123456789abcdef", "A".repeat(43));
        let rest: String = coor[1..]
            .bytes()
            .map(|byte| format!("%{byte:02x}"))
            .collect();
        let bad = Endpoint::parse(&format!("https://coor.example.workers.dev/{coor}")).unwrap();
        assert_eq!(bad.health_url().unwrap_err().exit_code(), 2);
        assert_eq!(bad.stream_url(&channel()).unwrap_err().exit_code(), 2);
        assert_eq!(
            bad.http_url(&channel(), "login").unwrap_err().exit_code(),
            2
        );
        let e = Endpoint::parse("https://coor.example.workers.dev/").unwrap();
        for tail in [
            format!("messages?after=1&x={coor}"),
            format!("leases/issue%3A7?reason=%+c{rest}"),
        ] {
            assert_eq!(
                e.http_url(&channel(), &tail).unwrap_err().exit_code(),
                2,
                "{tail}"
            );
        }
        assert!(e.health_url().is_ok() && e.stream_url(&channel()).is_ok());
    }

    #[test]
    fn https_address_gives_routes() {
        let e = Endpoint::parse("https://coor.example.workers.dev/").unwrap();
        assert!(e.tls());
        assert_eq!(e.port(), 443);
        assert_eq!(
            e.http_url(&channel(), "messages").unwrap(),
            "https://coor.example.workers.dev/v1/channels/NeoTech/Camcraft/messages"
        );
        assert_eq!(
            e.stream_url(&channel()).unwrap(),
            "wss://coor.example.workers.dev/v1/channels/NeoTech/Camcraft/stream"
        );
    }

    #[test]
    fn prefix_and_port_are_kept() {
        let e = Endpoint::parse("http://127.0.0.1:8787/coor/").unwrap();
        assert!(!e.tls());
        assert_eq!((e.host(), e.port()), ("127.0.0.1", 8787));
        assert_eq!(
            e.stream_url(&channel()).unwrap(),
            "ws://127.0.0.1:8787/coor/v1/channels/NeoTech/Camcraft/stream"
        );
        let v6 = Endpoint::parse("http://[::1]:9000").unwrap();
        assert_eq!(v6.host(), "::1");
        assert!(v6
            .http_url(&channel(), "messages")
            .unwrap()
            .starts_with("http://[::1]:9000/v1/"));
    }

    #[test]
    fn plain_http_never_uses_a_name_lookup() {
        // `localhost` goes to 127.0.0.1 in the URL and in the TCP target,
        // so a hosts file cannot send the clear-text token off the machine.
        for (url, authority) in [
            ("http://localhost:8787", "127.0.0.1:8787"),
            ("http://LocalHost", "127.0.0.1"),
        ] {
            let e = Endpoint::parse(url).unwrap();
            assert_eq!(e.host(), "127.0.0.1", "{url}");
            assert!(e.host().parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback()));
            assert_eq!(
                e.http_url(&channel(), "messages").unwrap(),
                format!("http://{authority}/v1/channels/NeoTech/Camcraft/messages")
            );
            assert!(e
                .stream_url(&channel())
                .unwrap()
                .starts_with(&format!("ws://{authority}/")));
        }
        // Each permitted plain address is a literal loopback address.
        for url in ["http://127.0.0.1:1", "http://127.9.9.9", "http://[::1]:2"] {
            let e = Endpoint::parse(url).unwrap();
            assert!(
                e.host().parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback()),
                "{url}"
            );
        }
        for url in [
            "http://localhost.example.com",
            "http://10.0.0.1",
            "http://[::2]",
            "http://0.0.0.0",
        ] {
            assert!(Endpoint::parse(url).is_err(), "{url}");
        }
        // With TLS the certificate proves the host, so the name stays.
        assert_eq!(
            Endpoint::parse("https://localhost:8443").unwrap().host(),
            "localhost"
        );
    }

    #[test]
    fn refuses_bad_addresses() {
        for url in [
            "",
            "coor.example.workers.dev",
            "ftp://example.com",
            "ws://example.com",
            "https://",
            "http://example.com",
            "https://user:pw@example.com",
            "https://example.com/?token=x",
            "https://example.com/#x",
            "https://exa mple.com",
            "http://localhost:0",
        ] {
            let err = Endpoint::parse(url).unwrap_err();
            assert!(matches!(err, CoorError::Config(_)), "{url}: {err:?}");
        }
    }

    #[test]
    fn the_base_url_reads_back_as_the_same_endpoint() {
        for url in [
            "https://coor.example.workers.dev/",
            "https://[::1]:8443/a/b/",
            "http://localhost:8787",
        ] {
            let endpoint = Endpoint::parse(url).unwrap();
            assert_eq!(
                Endpoint::parse(&endpoint.base_url().unwrap()).unwrap(),
                endpoint
            );
        }
    }

    #[test]
    fn error_text_does_not_repeat_the_address() {
        let err = Endpoint::parse("https://user:hunter2@example.com").unwrap_err();
        assert!(!err.to_string().contains("hunter2"));
    }
}
