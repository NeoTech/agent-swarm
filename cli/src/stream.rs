//! The WebSocket stream of a channel over TCP or TLS; RFC 6455 through the tungstenite crate, TLS through rustls, route from docs/protocol.md (section 5).

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use serde_json::Value;
use tungstenite::client::IntoClientRequest;
use tungstenite::http::header::{HeaderValue, AUTHORIZATION, USER_AGENT};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{HandshakeError, Message, WebSocket};

use crate::channel::Channel;
use crate::client_kind::{self, ClientKind};
use crate::credentials::Token;
use crate::endpoint::Endpoint;
use crate::error::CoorError;
use crate::http;

/// The largest frame and message that the client accepts. One message has
/// a body of at most 8 KiB; JSON escapes can make it six times longer.
const MAX_FRAME_BYTES: usize = 128 * 1024;

/// A TCP connection, plain (loopback only) or with TLS.
pub enum Conn {
    Plain(TcpStream),
    Tls(Box<StreamOwned<ClientConnection, TcpStream>>),
}

impl Conn {
    /// The longest wait of one read, at least 1 ms. It is set on the socket
    /// that the WebSocket reads: a clone of the socket does not share its
    /// timeout on Windows (#29).
    fn set_wait(&mut self, wait: Duration) -> Result<(), CoorError> {
        let socket = match self {
            Conn::Plain(tcp) => tcp,
            Conn::Tls(tls) => tls.get_mut(),
        };
        socket
            .set_read_timeout(Some(wait.max(Duration::from_millis(1))))
            .map_err(|err| transport("socket setup", err))
    }
}

impl Read for Conn {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            // A signal ended the wait early (EINTR): nothing came yet, and the
            // connection is good (#648). rustls itself reads again.
            Conn::Plain(s) => s.read(buf).map_err(|err| match err.kind() {
                ErrorKind::Interrupted => ErrorKind::WouldBlock.into(),
                _ => err,
            }),
            Conn::Tls(s) => s.read(buf),
        }
    }
}

impl Write for Conn {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Conn::Plain(s) => s.write(buf),
            Conn::Tls(s) => s.write(buf),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Conn::Plain(s) => s.flush(),
            Conn::Tls(s) => s.flush(),
        }
    }
}

/// What one read of the stream gave.
#[derive(Debug, PartialEq, Eq)]
pub enum Incoming {
    /// One text frame.
    Text(String),
    /// A frame with no message (ping, pong, binary). The broker is alive.
    Alive,
    /// Nothing came in the wait time.
    Idle,
    /// The broker closed the stream.
    Closed,
}

/// An open stream of one channel.
pub struct Stream {
    ws: WebSocket<Conn>,
}

fn transport(what: &str, err: impl std::fmt::Display) -> CoorError {
    CoorError::BrokerUnreachable(format!("{what}: {err}"))
}

fn tls_config() -> Result<Arc<ClientConfig>, CoorError> {
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|err| transport("TLS setup", err))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Arc::new(config))
}

fn open_tcp(endpoint: &Endpoint, limit: Duration) -> Result<TcpStream, CoorError> {
    let target = format!("{}:{}", endpoint.host(), endpoint.port());
    let addrs = (endpoint.host(), endpoint.port())
        .to_socket_addrs()
        .map_err(|err| transport(&format!("cannot find the address of {target}"), err))?;
    let mut last = None;
    for addr in addrs {
        match TcpStream::connect_timeout(&addr, limit) {
            Ok(tcp) => return Ok(tcp),
            Err(err) => last = Some(err),
        }
    }
    Err(match last {
        Some(err) => transport(&format!("cannot connect to {target}"), err),
        None => CoorError::BrokerUnreachable(format!("{target} has no address")),
    })
}

impl Stream {
    /// Open the stream of the channel. The token goes only into the
    /// `Authorization` header of the upgrade request. `client` names the
    /// kind of client (#463), and `pin` the version pin of its settings
    /// folder (#532); both are display only.
    pub fn connect(
        endpoint: &Endpoint,
        channel: &Channel,
        token: &Token,
        limit: Duration,
        client: &ClientKind,
        pin: Option<&str>,
    ) -> Result<Stream, CoorError> {
        // The checked URL first: a token in it is refused before any connection (#244).
        let url = endpoint.stream_url(channel)?;
        let tcp = open_tcp(endpoint, limit)?;
        tcp.set_read_timeout(Some(limit))
            .and_then(|()| tcp.set_write_timeout(Some(limit)))
            .and_then(|()| tcp.set_nodelay(true))
            .map_err(|err| transport("socket setup", err))?;
        let conn = if endpoint.tls() {
            let name = ServerName::try_from(endpoint.host().to_string()).map_err(|_| {
                CoorError::Config("bad worker_url: the host is not a valid TLS name".into())
            })?;
            let session = ClientConnection::new(tls_config()?, name)
                .map_err(|err| transport("TLS setup", err))?;
            Conn::Tls(Box::new(StreamOwned::new(session, tcp)))
        } else {
            Conn::Plain(tcp)
        };
        let mut request = url
            .into_client_request()
            .map_err(|err| transport("stream request", err))?;
        let mut auth = HeaderValue::from_str(&token.authorization()).map_err(|_| {
            CoorError::Config("the token has a character that a header cannot hold".into())
        })?;
        auth.set_sensitive(true);
        request.headers_mut().insert(AUTHORIZATION, auth);
        let protocol = HeaderValue::from(crate::PROTOCOL_VERSION);
        request
            .headers_mut()
            .insert(http::PROTOCOL_HEADER, protocol);
        if let Ok(agent) = HeaderValue::from_str(&http::user_agent()) {
            request.headers_mut().insert(USER_AGENT, agent);
        }
        if let Ok(kind) = HeaderValue::from_str(&client.header()) {
            request.headers_mut().insert(client_kind::HEADER, kind);
        }
        if let Some(Ok(pin)) = pin.map(HeaderValue::from_str) {
            request.headers_mut().insert(crate::pin::HEADER, pin);
        }
        if let Some(Ok(deny)) = client.deny_header().map(HeaderValue::from_str) {
            request.headers_mut().insert(client_kind::DENY_HEADER, deny);
        }
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_FRAME_BYTES))
            .max_frame_size(Some(MAX_FRAME_BYTES));
        let start = Instant::now();
        let mut shaken = tungstenite::client::client_with_config(request, conn, Some(config));
        // A wait that a signal ended early goes on, until the limit (#648).
        while let Err(HandshakeError::Interrupted(mut mid)) = shaken {
            let left = limit.saturating_sub(start.elapsed());
            if left.is_zero() {
                return Err(CoorError::BrokerUnreachable(
                    "the broker did not answer the stream request in time".into(),
                ));
            }
            mid.get_mut().get_mut().set_wait(left)?;
            shaken = mid.handshake();
        }
        match shaken {
            Ok((ws, _answer)) => Ok(Stream { ws }),
            // The loop above takes each of these.
            Err(err @ HandshakeError::Interrupted(_)) => Err(transport("stream handshake", err)),
            Err(HandshakeError::Failure(tungstenite::Error::Http(answer))) => {
                let status = answer.status().as_u16();
                let body = answer
                    .body()
                    .as_deref()
                    .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
                    .unwrap_or_default();
                Err(http::refusal(status, &body, token))
            }
            Err(HandshakeError::Failure(err)) => {
                Err(transport("stream handshake", token.scrub(&err.to_string())))
            }
        }
    }

    /// Send one JSON value as a text frame.
    pub fn send_json(&mut self, value: &Value) -> Result<(), CoorError> {
        self.ws
            .send(Message::text(value.to_string()))
            .map_err(|err| transport("stream write", err))
    }

    /// Send a WebSocket ping. A broker that is not there makes a later read
    /// or write fail.
    pub fn ping(&mut self) -> Result<(), CoorError> {
        self.ws
            .send(Message::Ping(Default::default()))
            .map_err(|err| transport("stream write", err))
    }

    /// Wait at most `wait` for one frame. A signal can end the wait early
    /// (EINTR): that is `Idle` too, and the connection stays open (#648).
    pub fn read(&mut self, wait: Duration) -> Result<Incoming, CoorError> {
        self.ws.get_mut().set_wait(wait)?;
        match self.ws.read() {
            Ok(Message::Text(text)) => Ok(Incoming::Text(text.as_str().to_string())),
            Ok(Message::Close(_)) => Ok(Incoming::Closed),
            Ok(_) => {
                // The answer to a ping waits in the write buffer. Send it now.
                match self.ws.flush() {
                    Ok(()) => Ok(Incoming::Alive),
                    Err(err) => Err(transport("stream write", err)),
                }
            }
            Err(tungstenite::Error::Io(err))
                if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
            {
                Ok(Incoming::Idle)
            }
            Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => {
                Ok(Incoming::Closed)
            }
            Err(err) => Err(transport("stream read", err)),
        }
    }
}
