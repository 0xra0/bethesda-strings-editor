//! Port of `gui/nexusmods_sso.py` — NexusMods Single Sign-On client.
//!
//! NexusMods' API Acceptable Use Policy forbids public apps from using pasted
//! *personal* API keys; SSO issues a per-user key through the browser instead.
//! Protocol 2: open a WebSocket to `wss://sso.nexusmods.com`, send
//! `{id, token, protocol: 2}`, have the user open
//! `https://www.nexusmods.com/sso?id=<uuid>&application=<slug>`, and read the
//! `api_key` the server pushes once the grant is approved. The reusable
//! `connection_token` is kept so a later sign-in can skip the browser step.
//!
//! The WebSocket is a minimal RFC 6455 client over stdlib `TcpStream` + `rustls`
//! free TLS via `ureq`'s ring dependency is not reusable for raw sockets, so the
//! frame codec here is pure and unit-tested; the socket part is deliberately
//! small. A non-TLS fallback is not attempted — the endpoint is TLS-only.

use rand::RngCore;
use serde::Deserialize;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

pub const DEFAULT_SLUG: &str = "0xra-bethesdastringseditor";
const SSO_WS_HOST: &str = "sso.nexusmods.com";
const SSO_WEB_URL: &str = "https://www.nexusmods.com/sso";

// WebSocket opcodes (RFC 6455 §5.2)
const OP_TEXT: u8 = 0x1;
const OP_CLOSE: u8 = 0x8;

/// The application slug used for the SSO page: env override, then the
/// registered default.
pub fn application_slug() -> String {
    match std::env::var("NEXUSMODS_SSO_SLUG") {
        Ok(v) if !v.trim().is_empty() => v.trim().to_string(),
        _ => DEFAULT_SLUG.to_string(),
    }
}

/// Encode a single (un-fragmented) client WebSocket frame.
///
/// Clients MUST mask every frame (RFC 6455 §5.3); a fixed `mask` makes the
/// output deterministic for tests.
pub fn encode_frame(payload: &[u8], opcode: u8, mask: Option<[u8; 4]>) -> Vec<u8> {
    let mask = mask.unwrap_or_else(|| {
        let mut m = [0u8; 4];
        rand::thread_rng().fill_bytes(&mut m);
        m
    });
    let mut header = Vec::with_capacity(payload.len() + 14);
    header.push(0x80 | (opcode & 0x0F)); // FIN=1 + opcode
    let n = payload.len();
    if n < 126 {
        header.push(0x80 | n as u8); // MASK=1 + length
    } else if n < 65536 {
        header.push(0x80 | 126);
        header.extend_from_slice(&(n as u16).to_be_bytes());
    } else {
        header.push(0x80 | 127);
        header.extend_from_slice(&(n as u64).to_be_bytes());
    }
    header.extend_from_slice(&mask);
    for (i, b) in payload.iter().enumerate() {
        header.push(b ^ mask[i & 3]);
    }
    header
}

/// Decode the first frame from `data`.
///
/// Returns `(opcode, payload, consumed)`, or `None` when `data` does not yet
/// contain a full frame. Server→client frames are never masked, but a mask bit
/// is honoured anyway for robustness.
pub fn decode_frame(data: &[u8]) -> Option<(u8, Vec<u8>, usize)> {
    if data.len() < 2 {
        return None;
    }
    let b0 = data[0];
    let b1 = data[1];
    let opcode = b0 & 0x0F;
    let masked = b1 & 0x80 != 0;
    let mut length = (b1 & 0x7F) as usize;
    let mut idx = 2;
    match length {
        126 => {
            if data.len() < idx + 2 {
                return None;
            }
            length = u16::from_be_bytes([data[idx], data[idx + 1]]) as usize;
            idx += 2;
        }
        127 => {
            if data.len() < idx + 8 {
                return None;
            }
            let mut bytes = [0u8; 8];
            bytes.copy_from_slice(&data[idx..idx + 8]);
            length = u64::from_be_bytes(bytes) as usize;
            idx += 8;
        }
        _ => {}
    }
    let mut mask = [0u8; 4];
    if masked {
        if data.len() < idx + 4 {
            return None;
        }
        mask.copy_from_slice(&data[idx..idx + 4]);
        idx += 4;
    }
    if data.len() < idx + length {
        return None;
    }
    let mut payload = data[idx..idx + length].to_vec();
    if masked {
        for (i, b) in payload.iter_mut().enumerate() {
            *b ^= mask[i & 3];
        }
    }
    Some((opcode, payload, idx + length))
}

/// Browser URL the user opens to authorise the SSO request.
pub fn build_sso_url(sso_id: &str, slug: &str) -> String {
    crate::trf!("{SSO_WEB_URL}?id={sso_id}&application={slug}", SSO_WEB_URL = SSO_WEB_URL, sso_id = sso_id, slug = slug)
}

#[derive(Debug, Clone)]
pub struct SsoResult {
    pub api_key: String,
    pub connection_token: String,
}

#[derive(Debug)]
pub enum SsoError {
    /// The user never authorised within the timeout. In protocol 2 an
    /// unregistered slug never produces a WebSocket error — it just never
    /// sends a key — so the slug is named here.
    Timeout(String),
    /// The server rejected the request or the transport failed.
    Connection(String),
    Cancelled,
}

#[derive(Deserialize)]
struct SsoMessage {
    #[serde(default)]
    success: Option<bool>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    data: Option<SsoData>,
}

#[derive(Deserialize)]
struct SsoData {
    #[serde(default)]
    connection_token: Option<String>,
    #[serde(default)]
    api_key: Option<String>,
}

/// Generate an SSO correlation id (UUID v4, no external crate).
pub fn new_sso_id() -> String {
    let mut bytes = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut bytes);
    bytes[6] = (bytes[6] & 0x0F) | 0x40; // version 4
    bytes[8] = (bytes[8] & 0x3F) | 0x80; // variant
    let h = bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    format!(
        "{}-{}-{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    )
}

/// Run the SSO flow and return the user's API key.
///
/// `on_url` is called with the authorisation URL once the WebSocket is live —
/// the GUI opens it in the user's browser. `connection_token` (from a prior
/// sign-in) lets the server skip the browser step when the grant is still
/// valid. `should_cancel` is polled for early abort.
pub fn request_api_key(
    on_url: &dyn Fn(&str),
    slug: &str,
    connection_token: Option<&str>,
    timeout: Duration,
    should_cancel: Option<&dyn Fn() -> bool>,
) -> Result<SsoResult, SsoError> {
    let sso_id = new_sso_id();
    let mut ws = WebSocket::connect().map_err(SsoError::Connection)?;

    let hello = serde_json::json!({
        "id": sso_id,
        "token": connection_token.unwrap_or(""),
        "protocol": 2,
    })
    .to_string();
    ws.send_text(&hello).map_err(SsoError::Connection)?;
    if std::env::var_os("SSO_DEBUG").is_some() {
        eprintln!("[sso] hello sent: {hello}");
    }

    let deadline = Instant::now() + timeout;
    let mut token = connection_token.unwrap_or("").to_string();
    let mut opened = false;

    while Instant::now() < deadline {
        if let Some(check) = should_cancel {
            if check() {
                return Err(SsoError::Cancelled);
            }
        }
        let Some(message) = ws.recv_text(Duration::from_secs(2)) else {
            continue;
        };
        if std::env::var_os("SSO_DEBUG").is_some() {
            eprintln!("[sso] frame: {message}");
        }
        let parsed: SsoMessage = match serde_json::from_str(&message) {
            Ok(p) => p,
            Err(_) => continue,
        };
        if parsed.success == Some(false) {
            let err = parsed.error.unwrap_or_else(|| "unknown error".into());
            return Err(SsoError::Connection(crate::trf!("Nexus Mods SSO rejected application '{slug}': {err}", slug = slug, err = err)));
        }
        if let Some(data) = &parsed.data {
            if let Some(t) = &data.connection_token {
                token = t.clone();
            }
            if !opened {
                on_url(&build_sso_url(&sso_id, slug));
                opened = true;
            }
            if let Some(key) = &data.api_key {
                return Ok(SsoResult {
                    api_key: key.clone(),
                    connection_token: token,
                });
            }
        }
    }

    Err(SsoError::Timeout(format!(
        "Timed out waiting for Nexus Mods authorisation for application '{slug}'. \
         If the browser showed \"Application ID was invalid\", that slug is not \
         registered with Nexus Mods — register the app (name + description + \
         logo) or enter the slug they assigned you in Settings → NexusMods."
    )))
}

fn connect_socket() -> Result<TlsStream, String> {
    use rustls::pki_types::ServerName;

    let tcp = TcpStream::connect((SSO_WS_HOST, 443)).map_err(|e| crate::trf!("SSO connect: {e}", e = e))?;
    tcp.set_read_timeout(Some(Duration::from_millis(250)))
        .map_err(|e| e.to_string())?;
    tcp.set_nodelay(true).ok();

    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    // Name the provider explicitly: a bare `builder()` panics when no
    // process-level CryptoProvider is installed, and other crates in the tree
    // (ureq) pick their own — so we must not rely on a global default here.
    // aws-lc-rs: rustls 0.23.48 deprecates the ring provider (no PQ support)
    let provider = rustls::crypto::aws_lc_rs::default_provider();
    let config = rustls::ClientConfig::builder_with_provider(provider.into())
        .with_safe_default_protocol_versions()
        .map_err(|e| crate::trf!("SSO TLS config: {e}", e = e))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let server_name =
        ServerName::try_from(SSO_WS_HOST.to_string()).map_err(|e| crate::trf!("SSO hostname: {e}", e = e))?;
    let connection = rustls::ClientConnection::new(std::sync::Arc::new(config), server_name)
        .map_err(|e| crate::trf!("SSO TLS: {e}", e = e))?;
    Ok(rustls::StreamOwned::new(connection, tcp))
}

/// A TLS stream that reads and writes (rustls over TCP).
type TlsStream = rustls::StreamOwned<rustls::ClientConnection, TcpStream>;

/// A minimal blocking WebSocket over an established TLS stream.
struct WebSocket {
    stream: TlsStream,
    buffer: Vec<u8>,
}

impl WebSocket {
    /// TLS connect + RFC-6455 HTTP upgrade handshake — without the upgrade the
    /// server silently ignores everything (the first bug this live run found:
    /// the port sent frames straight onto a plain TLS stream and the SSO
    /// server never answered).
    fn connect() -> Result<Self, String> {
        let mut stream = connect_socket()?;
        // Sec-WebSocket-Key: 16 random bytes, base64 (Python: os.urandom(16))
        use rand::RngCore;
        let mut key_bytes = [0u8; 16];
        rand::thread_rng().fill_bytes(&mut key_bytes);
        let key = base64_encode(&key_bytes);
        let request = format!(
            "GET / HTTP/1.1\r\nHost: {SSO_WS_HOST}\r\nUpgrade: websocket\r\n\
             Connection: Upgrade\r\nSec-WebSocket-Key: {key}\r\n\
             Sec-WebSocket-Version: 13\r\n\r\n"
        );
        stream
            .write_all(request.as_bytes())
            .map_err(|e| crate::trf!("SSO handshake write: {e}", e = e))?;
        // read until \r\n\r\n, keeping any frame bytes that follow the header
        let mut resp = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let n = stream
                .read(&mut chunk)
                .map_err(|e| crate::trf!("SSO handshake read: {e}", e = e))?;
            if n == 0 {
                return Err("SSO server closed during handshake".into());
            }
            resp.extend_from_slice(&chunk[..n]);
            if resp.len() > 65_536 {
                return Err("SSO handshake response too large".into());
            }
            if let Some(pos) = find_subslice(&resp, b"\r\n\r\n") {
                let status_line = String::from_utf8_lossy(&resp[..pos]);
                if !status_line.contains(" 101 ") {
                    return Err(crate::trf!("SSO handshake failed: {status_line}", status_line = status_line));
                }
                let rest = resp[pos + 4..].to_vec();
                return Ok(Self {
                    stream,
                    buffer: rest,
                });
            }
        }
    }
}

/// `haystack.find(needle)` for byte slices.
fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// Minimal base64 (standard alphabet, padded) — enough for the handshake key.
fn base64_encode(data: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

impl WebSocket {
    fn send_text(&mut self, text: &str) -> Result<(), String> {
        let frame = encode_frame(text.as_bytes(), OP_TEXT, None);
        self.stream
            .write_all(&frame)
            .map_err(|e| crate::trf!("SSO socket write: {e}", e = e))
    }

    /// Read one text message, giving up after `slice` without a full frame.
    /// The underlying socket has a 250 ms read timeout, so cancellation and
    /// the overall deadline stay responsive.
    fn recv_text(&mut self, slice: Duration) -> Option<String> {
        let deadline = Instant::now() + slice;
        let mut chunk = [0u8; 4096];
        loop {
            while let Some((opcode, payload, consumed)) = decode_frame(&self.buffer) {
                self.buffer.drain(..consumed);
                match opcode {
                    OP_TEXT => {
                        return String::from_utf8(payload).ok();
                    }
                    OP_CLOSE => return None,
                    _ => continue, // ping/pong and fragments are skipped
                }
            }
            if Instant::now() >= deadline {
                return None;
            }
            match self.stream.read(&mut chunk) {
                Ok(0) => return None, // closed
                Ok(n) => self.buffer.extend_from_slice(&chunk[..n]),
                // read timeout: loop back and re-check the deadline
                Err(_) => continue,
            }
        }
    }
}
