//! The WebSocket to Home Assistant: the address, TLS, authentication, and reading and sending
//! frames. No error carries the token.

use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use nidoo_ha::protocol::{self, Incoming, Request};
use serde_json::Value;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream};

/// The socket to HA.
pub type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// Largest frame accepted: `get_states` on a big install runs to a few MB.
const MAX_MESSAGE: usize = 64 * 1024 * 1024;

/// Why the link could not be made or ended. The messages are fixed texts.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LinkError {
    #[error("the address is not valid")]
    BadAddress,
    /// HA answered `auth_invalid`: the token is wrong or was revoked.
    #[error("bad credentials")]
    Refused,
    #[error("timed out")]
    TimedOut,
    #[error("unreachable")]
    Unreachable,
    /// HA's certificate does not chain to a public root: only those are trusted, so a
    /// self-signed certificate is refused.
    #[error("the certificate is not trusted")]
    Certificate,
    /// The TLS handshake failed for another reason (an `https://` address on a plain port).
    #[error("the secure connection failed")]
    Tls,
    /// The socket closed or sent something the bridge cannot follow.
    #[error("the connection was lost")]
    Lost,
    /// A request HA answered with `success: false`.
    #[error("home assistant refused the request")]
    Failed,
}

/// `<url>/api/websocket` with `http` → `ws` and `https` → `wss`; `None` for another scheme.
pub fn websocket_url(url: &str) -> Option<String> {
    let url = url.trim().trim_end_matches('/');
    let (scheme, rest) = url.split_once("://")?;
    let ws = match scheme.to_ascii_lowercase().as_str() {
        "http" => "ws",
        "https" => "wss",
        _ => return None,
    };
    (!rest.is_empty()).then(|| format!("{ws}://{rest}/api/websocket"))
}

/// rustls with the aws-lc-rs provider and the webpki roots, passed explicitly so the
/// process-wide provider is never consulted (two providers are compiled in).
fn tls() -> Option<Connector> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .ok()?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Some(Connector::Rustls(Arc::new(config)))
}

/// Connects and authenticates within `timeout`; returns the socket and HA's version.
pub async fn connect(
    url: &str,
    token: &str,
    timeout: Duration,
) -> Result<(Socket, Option<String>), LinkError> {
    let address = websocket_url(url).ok_or(LinkError::BadAddress)?;
    let attempt = async {
        let config = tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default()
            .max_message_size(Some(MAX_MESSAGE))
            .max_frame_size(Some(MAX_MESSAGE));
        let connector = if address.starts_with("wss://") {
            Some(tls().ok_or(LinkError::Unreachable)?)
        } else {
            None
        };
        let (mut socket, _) = tokio_tungstenite::connect_async_tls_with_config(
            address.as_str(),
            Some(config),
            false,
            connector,
        )
        .await
        .map_err(classify)?;
        loop {
            match next(&mut socket).await? {
                Incoming::AuthRequired => send(&mut socket, protocol::auth(token)).await?,
                Incoming::AuthOk { version } => return Ok((socket, version)),
                Incoming::AuthInvalid => return Err(LinkError::Refused),
                _ => {}
            }
        }
    };
    tokio::time::timeout(timeout, attempt)
        .await
        .map_err(|_| LinkError::TimedOut)?
}

/// Why a WebSocket connect failed. rustls reports a handshake failure as an I/O error that
/// wraps its own.
fn classify(error: tokio_tungstenite::tungstenite::Error) -> LinkError {
    use tokio_tungstenite::tungstenite::Error;
    match error {
        Error::Url(_) => LinkError::BadAddress,
        Error::Tls(_) => LinkError::Tls,
        Error::Io(io) => match io.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>()) {
            Some(rustls::Error::InvalidCertificate(_)) => LinkError::Certificate,
            Some(_) => LinkError::Tls,
            None => LinkError::Unreachable,
        },
        _ => LinkError::Unreachable,
    }
}

/// Sends a text frame.
pub async fn send(socket: &mut Socket, text: String) -> Result<(), LinkError> {
    socket
        .send(Message::Text(text.into()))
        .await
        .map_err(|_| LinkError::Lost)
}

/// The next message the bridge acts on; frames it does not act on are skipped.
pub async fn next(socket: &mut Socket) -> Result<Incoming, LinkError> {
    loop {
        match socket.next().await {
            Some(Ok(Message::Text(text))) => {
                if let Some(incoming) = protocol::parse(&text) {
                    return Ok(incoming);
                }
            }
            Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return Err(LinkError::Lost),
            Some(Ok(_)) => {}
        }
    }
}

/// Sends `request` with `id` and waits for its result, skipping anything else.
pub async fn ask(socket: &mut Socket, id: u64, request: &Request) -> Result<Value, LinkError> {
    send(socket, protocol::request(id, request)).await?;
    loop {
        if let Incoming::Result {
            id: got,
            success,
            result,
        } = next(socket).await?
            && got == id
        {
            return if success {
                Ok(result)
            } else {
                Err(LinkError::Failed)
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn websocket_address() {
        assert_eq!(
            websocket_url("http://homeassistant.local:8123/").as_deref(),
            Some("ws://homeassistant.local:8123/api/websocket")
        );
        assert_eq!(
            websocket_url("HTTPS://ha.example.com").as_deref(),
            Some("wss://ha.example.com/api/websocket")
        );
        assert_eq!(websocket_url("ftp://x"), None);
        assert_eq!(websocket_url("http://"), None);
        assert_eq!(websocket_url("nope"), None);
    }

    #[test]
    fn connect_failures_are_told_apart() {
        use std::io::{Error as Io, ErrorKind};
        use tokio_tungstenite::tungstenite::Error;
        let tls = |e: rustls::Error| Error::Io(Io::new(ErrorKind::InvalidData, e));
        assert_eq!(
            classify(tls(rustls::Error::InvalidCertificate(
                rustls::CertificateError::UnknownIssuer
            ))),
            LinkError::Certificate
        );
        assert_eq!(
            classify(tls(rustls::Error::General("bad".into()))),
            LinkError::Tls
        );
        assert_eq!(
            classify(Error::Io(Io::from(ErrorKind::ConnectionRefused))),
            LinkError::Unreachable
        );
        assert_eq!(classify(Error::ConnectionClosed), LinkError::Unreachable);
    }

    #[test]
    fn the_tls_config_builds() {
        assert!(tls().is_some());
    }
}
