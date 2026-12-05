//! Recognize the fixed session-open diagnostics of the pinned Windows H.264 encoder.

use nw_domain::DomainError;
use std::sync::{
    OnceLock,
    atomic::{AtomicBool, Ordering},
};

const PREFIX: &[u8] = b"[h264_nvenc @ ";
const OPEN_FAILURE: &[u8] = b"OpenEncodeSessionEx failed";
const MAX_LINE_BYTES: usize = 512;
const MAX_SCAN_BYTES: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::process::media_session) enum OpenFailure {
    DeviceUnavailable,
    AllocationFailed,
}

impl OpenFailure {
    pub(super) fn into_error(self) -> DomainError {
        let (code, message) = match self {
            Self::DeviceUnavailable => (
                "GPU_ROUTE_UNAVAILABLE",
                "The reviewed NVIDIA device could not open an H.264 encoder session",
            ),
            Self::AllocationFailed => (
                "GPU_ALLOCATION_FAILED",
                "The reviewed NVIDIA device could not allocate memory for the H.264 encoder session",
            ),
        };
        DomainError::new(code, message).field("settings.compute.device")
    }
}

#[derive(Default)]
pub(in crate::process::media_session) struct Receipt {
    // Evidence is tentative until the coordinator finishes its ordinary drain.
    observed: OnceLock<OpenFailure>,
    confirmed: AtomicBool,
}

impl Receipt {
    pub(in crate::process::media_session) fn record(&self, failure: OpenFailure) {
        let _ = self.observed.set(failure);
    }

    pub(in crate::process::media_session) fn confirm(&self) {
        self.confirmed.store(true, Ordering::Release);
    }

    pub(super) fn confirmed(&self) -> Option<OpenFailure> {
        if self.confirmed.load(Ordering::Acquire) {
            self.observed.get().copied()
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Default)]
enum FirstLine {
    #[default]
    Unread,
    Match(OpenFailure),
    Refused,
}

pub(in crate::process::media_session) struct Scan {
    line: Vec<u8>,
    first: FirstLine,
    remaining: usize,
}

impl Default for Scan {
    fn default() -> Self {
        Self {
            line: Vec::with_capacity(MAX_LINE_BYTES),
            first: FirstLine::Unread,
            remaining: MAX_SCAN_BYTES,
        }
    }
}

impl Scan {
    pub(in crate::process::media_session) fn feed(&mut self, bytes: &[u8]) {
        if bytes.len() > self.remaining {
            self.first = FirstLine::Refused;
            return;
        }
        self.remaining -= bytes.len();
        for segment in bytes.split_inclusive(|&byte| byte == b'\n') {
            if matches!(self.first, FirstLine::Refused) {
                return;
            }
            let complete = segment.ends_with(b"\n");
            let text = segment.strip_suffix(b"\n").unwrap_or(segment);
            if text.len() > MAX_LINE_BYTES - self.line.len() {
                self.first = FirstLine::Refused;
                return;
            }
            self.line.extend_from_slice(text);
            if complete {
                let text = self.line.strip_suffix(b"\r").unwrap_or(&self.line);
                // A forged marker after media-supplied text cannot establish
                // provenance. A second marker also makes the cause ambiguous.
                self.first = match self.first {
                    FirstLine::Unread => decode_line(text)
                        .map(FirstLine::Match)
                        .unwrap_or(FirstLine::Refused),
                    FirstLine::Match(_) if ambiguous(text) => FirstLine::Refused,
                    _ => self.first,
                };
                self.line.clear();
            }
        }
    }

    pub(in crate::process::media_session) fn finished(self) -> Option<OpenFailure> {
        match self.first {
            FirstLine::Match(failure) if self.line.is_empty() => Some(failure),
            _ => None,
        }
    }
}

fn ambiguous(line: &[u8]) -> bool {
    line.windows(OPEN_FAILURE.len())
        .any(|window| window == OPEN_FAILURE)
        || line.starts_with(b"    Last message repeated ")
        || line
            .iter()
            .any(|&byte| !matches!(byte, b'\t' | b' '..=b'~'))
}

fn decode_line(line: &[u8]) -> Option<OpenFailure> {
    let (address, body) = line.strip_prefix(PREFIX)?.split_at_checked(16)?;
    // Pinned MinGW x64 plain %p, padded lowercase without a 0x prefix.
    if !address
        .iter()
        .all(|&byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        || address == b"0000000000000000"
    {
        return None;
    }
    match body.strip_prefix(b"] OpenEncodeSessionEx failed: ")? {
        b"no encode device (1): (no details)"
        | b"unsupported device (2): (no details)"
        | b"device does not exist (5): (no details)" => Some(OpenFailure::DeviceUnavailable),
        b"out of memory (10): (no details)" => Some(OpenFailure::AllocationFailed),
        _ => None,
    }
}

#[cfg(test)]
pub(in crate::process::media_session) fn exercise() {
    const PREFIX: &str = "[h264_nvenc @ 000001acdef12345] OpenEncodeSessionEx failed: ";
    let reports = [
        ("no encode device (1)", OpenFailure::DeviceUnavailable),
        ("unsupported device (2)", OpenFailure::DeviceUnavailable),
        ("device does not exist (5)", OpenFailure::DeviceUnavailable),
        ("out of memory (10)", OpenFailure::AllocationFailed),
    ];
    for (message, expected) in reports {
        let mut transcript = format!("{PREFIX}{message}: (no details)\r\n").into_bytes();
        transcript.extend(b"[out#0/matroska @ 000001acdef12345] encoder exited\n".repeat(128));
        assert!(transcript.len() > 4096);
        for width in [1, 7, 512, 8192] {
            let mut scan = Scan::default();
            for part in transcript.chunks(width) {
                scan.feed(part);
            }
            assert_eq!(scan.finished(), Some(expected));
        }
    }
    let valid = format!("{PREFIX}no encode device (1): (no details)\n");
    for bad in [
        valid.trim_end().to_owned(),
        valid.replace("h264_nvenc", "libx264"),
        valid.replace("000001acdef12345", "000001ACDEF12345"),
        valid.replace("000001acdef12345", "0x01acdef123abcd"),
        valid.replace("000001acdef12345", "0000000000000000"),
        valid.replace("device (1)", "device (2)"),
        valid.replace("(no details)", "C:\\user\\private media"),
        valid.replace("OpenEncodeSessionEx", "InitializeEncoder"),
        format!("[matroska @ 000001acdef12345] invalid input path\n{valid}"),
        format!("{valid}{valid}"),
        format!("{valid}borrowed {PREFIX}unexpected\n"),
        format!("{valid}unfinished line"),
        format!("{valid}{}\n", "x".repeat(MAX_LINE_BYTES + 1)),
        format!(
            "{valid}{}",
            "ordinary diagnostic\n".repeat(MAX_SCAN_BYTES / 19 + 1)
        ),
        format!("{valid}    Last message repeated 1 times\n"),
    ] {
        let mut scan = Scan::default();
        scan.feed(bad.as_bytes());
        assert_eq!(scan.finished(), None, "Unexpected diagnostic for {bad:?}");
    }
    let receipt = Receipt::default();
    receipt.record(OpenFailure::AllocationFailed);
    assert_eq!(receipt.confirmed(), None);
    receipt.confirm();
    let error = receipt.confirmed().unwrap().into_error();
    assert_eq!(error.code, "GPU_ALLOCATION_FAILED");
    assert_eq!(error.field.as_deref(), Some("settings.compute.device"));
    assert!(!error.retryable && !nw_domain::execution::process_lifetime_uncertain(&error));
    assert_eq!(
        error.exit_code(),
        DomainError::new("PROCESS_FAILED", "generic media exit").exit_code()
    );
}
