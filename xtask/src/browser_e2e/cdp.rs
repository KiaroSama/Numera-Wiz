//! RFC 6455 minimal loopback WebSocket client for Chrome DevTools Protocol (CDP).

use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;
use uuid::Uuid;

pub struct CdpClient {
    stream: TcpStream,
    leftover: Vec<u8>,
    msg_id: u64,
    pub exceptions: Vec<String>,
}

impl CdpClient {
    pub fn connect(ws_url: &str) -> Result<Self> {
        // Chrome DevTools Protocol exposes loopback-only (`127.0.0.1`/`localhost`) plaintext WS.
        let rest = ws_url
            .strip_prefix("ws://") // nosemgrep: javascript.lang.security.detect-insecure-websocket.detect-insecure-websocket
            .context("Refusing non-ws CDP endpoint")?;
        let (host_port, path_part) = rest.split_once('/').unwrap_or((rest, ""));
        let (host, port_str) = host_port
            .rsplit_once(':')
            .context("CDP endpoint missing port")?;
        ensure!(
            host == "127.0.0.1" || host == "localhost",
            "Refusing non-loopback CDP endpoint: {host}"
        );
        let port: u16 = port_str.parse().context("Invalid CDP port")?;
        ensure!((1024..=65535).contains(&port), "Invalid CDP port: {port}");
        let path = format!("/{path_part}");

        let mut stream = TcpStream::connect(("127.0.0.1", port)).context("connect CDP socket")?;
        stream.set_read_timeout(Some(Duration::from_secs(15)))?;
        stream.set_write_timeout(Some(Duration::from_secs(15)))?;

        let key = STANDARD.encode(Uuid::new_v4().as_bytes());
        let req = format!(
            "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
        );
        stream.write_all(req.as_bytes())?;

        let mut buf = Vec::new();
        let mut tmp = [0u8; 1024];
        let split = loop {
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos;
            }
            let n = stream.read(&mut tmp)?;
            ensure!(n > 0, "CDP WebSocket handshake closed unexpectedly");
            buf.extend_from_slice(&tmp[..n]);
            ensure!(buf.len() < 65_536, "CDP handshake headers exceeded 64 KiB");
        };
        let header = String::from_utf8_lossy(&buf[..split]);
        let leftover = buf[split + 4..].to_vec();
        // RFC 6455 section 1.3 requires the protocol accept digest (non-secret handshake check).
        let accept_input = format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
        let expected = STANDARD.encode(rfc6455_ws_accept_digest(accept_input.as_bytes()));
        ensure!(
            header.contains(&expected),
            "CDP WebSocket handshake accept mismatch"
        );

        Ok(Self {
            stream,
            leftover,
            msg_id: 0,
            exceptions: Vec::new(),
        })
    }

    pub fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.msg_id += 1;
        let id = self.msg_id;
        let body = serde_json::to_vec(&json!({
            "id": id,
            "method": method,
            "params": params,
        }))?;
        self.send_frame(&body, 1)?;
        loop {
            let msg = self.recv_message()?;
            if msg.get("method").and_then(Value::as_str) == Some("Runtime.exceptionThrown") {
                let text = msg
                    .pointer("/params/exceptionDetails/text")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown JS/WASM exception");
                self.exceptions.push(text.to_owned());
                continue;
            }
            if msg.get("id").and_then(Value::as_u64) == Some(id) {
                if let Some(err) = msg.get("error") {
                    bail!("CDP {method} failed: {err}");
                }
                return Ok(msg.get("result").cloned().unwrap_or(Value::Null));
            }
        }
    }

    fn read_exact(&mut self, count: usize) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(count);
        if !self.leftover.is_empty() {
            let take = count.min(self.leftover.len());
            out.extend_from_slice(&self.leftover[..take]);
            self.leftover.drain(..take);
        }
        while out.len() < count {
            let need = count - out.len();
            let mut chunk = vec![0u8; need.min(65_536)];
            let n = self.stream.read(&mut chunk)?;
            ensure!(n > 0, "CDP WebSocket stream closed");
            out.extend_from_slice(&chunk[..n]);
        }
        Ok(out)
    }

    fn send_frame(&mut self, payload: &[u8], opcode: u8) -> Result<()> {
        let mask = *Uuid::new_v4().as_bytes();
        let mut header = Vec::with_capacity(14);
        header.push(0x80 | opcode);
        let len = payload.len();
        if len < 126 {
            header.push(0x80 | (len as u8));
        } else if len < 65_536 {
            header.push(0x80 | 126);
            header.extend_from_slice(&(len as u16).to_be_bytes());
        } else {
            header.push(0x80 | 127);
            header.extend_from_slice(&(len as u64).to_be_bytes());
        }
        header.extend_from_slice(&mask[..4]);
        let mut frame = Vec::with_capacity(header.len() + len);
        frame.extend_from_slice(&header);
        for (i, b) in payload.iter().enumerate() {
            frame.push(b ^ mask[i % 4]);
        }
        self.stream.write_all(&frame)?;
        Ok(())
    }

    fn recv_message(&mut self) -> Result<Value> {
        let mut fragments = Vec::new();
        loop {
            let hdr = self.read_exact(2)?;
            let fin = (hdr[0] & 0x80) != 0;
            let opcode = hdr[0] & 0x0F;
            let mut length = (hdr[1] & 0x7F) as usize;
            if length == 126 {
                let ext = self.read_exact(2)?;
                length = u16::from_be_bytes([ext[0], ext[1]]) as usize;
            } else if length == 127 {
                let ext = self.read_exact(8)?;
                length = u64::from_be_bytes(ext.try_into().unwrap_or([0; 8])) as usize;
            }
            let data = self.read_exact(length)?;
            match opcode {
                9 => self.send_frame(&data, 10)?,
                8 => bail!("CDP WebSocket closed by browser"),
                0..=2 => {
                    fragments.extend_from_slice(&data);
                    if fin {
                        let parsed: Value =
                            serde_json::from_slice(&fragments).context("parse CDP JSON message")?;
                        return Ok(parsed);
                    }
                }
                _ => {}
            }
        }
    }
}

/// RFC 6455 `Sec-WebSocket-Accept` 20-byte protocol digest (FIPS 180-4, non-cryptographic).
fn rfc6455_ws_accept_digest(input: &[u8]) -> [u8; 20] {
    let mut h0: u32 = 0x6745_2301;
    let mut h1: u32 = 0xEFCD_AB89;
    let mut h2: u32 = 0x98BA_DCFE;
    let mut h3: u32 = 0x1032_5476;
    let mut h4: u32 = 0xC3D2_E1F0;

    let bit_len = (input.len() as u64) * 8;
    let mut msg = input.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 80];
        for (i, word) in chunk.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }
    let mut out = [0u8; 20];
    out[0..4].copy_from_slice(&h0.to_be_bytes());
    out[4..8].copy_from_slice(&h1.to_be_bytes());
    out[8..12].copy_from_slice(&h2.to_be_bytes());
    out[12..16].copy_from_slice(&h3.to_be_bytes());
    out[16..20].copy_from_slice(&h4.to_be_bytes());
    out
}
