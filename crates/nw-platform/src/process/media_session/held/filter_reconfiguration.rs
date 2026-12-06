//! Observe the pinned Windows FFmpeg filter diagnostic before tail retention.
use crate::process::RunOutput;
use nw_domain::{DomainError, Result, execution::NativeNvidiaClosure};
use std::sync::OnceLock;

const PREFIX: &[u8] = b"[vf#0:0 @ ";
const MESSAGE: &[u8] = b"] [info] Reconfiguring filter graph";
const OUTPUT_START: &[u8] = b"[info] Output #0, matroska, to '";
const MAX_LINE: usize = 512;
const SELECTED_OPTIONS: &[(&str, &str)] = &[
    ("-v", "repeat+level+info"),
    ("-reinit_filter:0", "1"),
    ("-drop_changed:0", "0"),
];

pub(super) fn matches_reviewed_options(args: &[String]) -> bool {
    let Some(input) = args.iter().position(|arg| arg == "-i") else {
        return false;
    };
    let (before, after) = args.split_at(input);
    let mut maps = args.windows(2).filter(|pair| pair[0] == "-map");
    after.get(1).is_some_and(|arg| arg == "fd:")
        && !after[1..].iter().any(|arg| arg == "-i")
        && maps.next().is_some_and(|pair| pair[1] == "0:0")
        && maps.next().is_none()
        && SELECTED_OPTIONS.iter().all(|&(key, value)| {
            let mut options = before.windows(2).filter(|pair| pair[0] == key);
            options.next().is_some_and(|pair| pair[1] == value)
                && options.next().is_none()
                && !after.iter().any(|arg| arg == key)
        })
        && args.iter().all(|arg| {
            !matches!(
                arg.as_str(),
                "-loglevel" | "-reinit_filter" | "-drop_changed"
            ) && (!arg.starts_with("-reinit_filter:") || arg == "-reinit_filter:0")
                && (!arg.starts_with("-drop_changed:") || arg == "-drop_changed:0")
        })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Change {
    Video,
    DisplayMatrix,
    HardwareFrames,
    Combined,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Finding {
    Stable,
    Changed { kind: Change, line_end: u64 },
    Unverified,
}

#[derive(Default)]
pub(in crate::process::media_session) struct Receipt(OnceLock<Finding>);

impl Receipt {
    pub(in crate::process::media_session) fn close(&self, scan: Scan) {
        let _ = self.0.set(scan.finished());
    }

    pub(super) fn invalidate(
        &self,
        result: Result<RunOutput>,
        closure: &NativeNvidiaClosure,
        diagnostic_bytes: u64,
    ) -> Result<RunOutput> {
        if result
            .as_ref()
            .is_err_and(|cause| cause.code != "PROCESS_FAILED")
        {
            return result;
        }
        match self.0.get() {
            Some(Finding::Changed { kind, line_end }) => {
                tracing::info!(
                    target: "nw_engine",
                    job_id = %closure.job_id,
                    plan_sha256 = %closure.plan_sha256,
                    change = ?kind,
                    diagnostic_bytes,
                    diagnostic_line_end = line_end,
                    "The settled CUDA filter attempt observed an unexpected format change"
                );
                Err(DomainError::new(
                    "INPUT_FORMAT_CHANGED",
                    "The CUDA filter input changed during the reviewed render. No verified output was published.",
                ))
            }
            Some(Finding::Stable) => result,
            _ if result.is_err() => result,
            _ => Err(DomainError::new(
                "FILTER_DIAGNOSTIC_UNVERIFIED",
                "The CUDA filter did not provide a complete, verified format diagnostic stream",
            )),
        }
    }
}

pub(in crate::process::media_session) struct Scan {
    line: Vec<u8>,
    overlong: bool,
    output_started: bool,
    seen: u64,
    finding: Option<Finding>,
}

impl Default for Scan {
    fn default() -> Self {
        Self {
            line: Vec::with_capacity(MAX_LINE),
            overlong: false,
            output_started: false,
            seen: 0,
            finding: None,
        }
    }
}

impl Scan {
    pub(in crate::process::media_session) fn feed(&mut self, bytes: &[u8]) {
        if self.finding.is_some() {
            return;
        }
        for piece in bytes.split_inclusive(|&byte| byte == b'\n') {
            self.seen = self.seen.saturating_add(piece.len() as u64);
            let part = piece.strip_suffix(b"\n").unwrap_or(piece);
            let room = MAX_LINE - self.line.len();
            self.line.extend_from_slice(&part[..part.len().min(room)]);
            self.overlong |= part.len() > room;
            if piece.ends_with(b"\n") {
                if let Some(body) = message(&self.line) {
                    self.finding = Some(if self.overlong || !self.output_started {
                        Finding::Unverified
                    } else {
                        reason(body).map_or(Finding::Unverified, |kind| Finding::Changed {
                            kind,
                            line_end: self.seen,
                        })
                    });
                    return;
                }
                self.output_started |= self.line.starts_with(OUTPUT_START);
                self.line.clear();
                self.overlong = false;
            }
        }
    }

    fn finished(self) -> Finding {
        self.finding.unwrap_or_else(|| {
            if !self.output_started || self.line.starts_with(PREFIX) {
                Finding::Unverified
            } else {
                Finding::Stable
            }
        })
    }
}

fn message(line: &[u8]) -> Option<&str> {
    let line = line.strip_prefix(PREFIX)?;
    let address_end = line.iter().position(|&byte| byte == b']')?;
    let (address, body) = line.split_at(address_end);
    let body = body.strip_prefix(MESSAGE)?;
    if address.len() != 16
        || !address
            .iter()
            .all(|&c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
        || address == b"0000000000000000"
    {
        return Some("");
    }
    Some(std::str::from_utf8(body.strip_suffix(b"\r").unwrap_or(body)).unwrap_or_default())
}

fn reason(body: &str) -> Option<Change> {
    let full = body.strip_prefix(" because ")?;
    let (body, hardware) = full
        .strip_suffix(", hwaccel changed")
        .map_or((full, false), |base| (base, true));
    let (body, matrix) = body
        .strip_suffix(", display matrix changed")
        .map_or((body, false), |base| (base, true));
    if body == "hwaccel changed" && !hardware && !matrix {
        return Some(Change::HardwareFrames);
    }
    if body == "display matrix changed" && !matrix {
        return Some(if hardware {
            Change::Combined
        } else {
            Change::DisplayMatrix
        });
    }
    let video = body.strip_prefix("video parameters changed to ")?;
    let (format, rest) = video.split_once('(')?;
    let (signal, rest) = rest.split_once("), ")?;
    let (range, matrix_name) = signal.split_once(", ")?;
    let (raster, alpha) = rest.split_once(", ")?;
    let (width, height) = raster.split_once('x')?;
    let dimension = |text: &str| {
        text.parse::<u16>()
            .is_ok_and(|value| value != 0 && value.to_string() == text)
    };
    let token = |text: &str| {
        (1..=32).contains(&text.len())
            && text
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
    };
    ([format, range, matrix_name].into_iter().all(token)
        && dimension(width)
        && dimension(height)
        && matches!(
            alpha,
            "unspecified alpha" | "straight alpha" | "premultiplied alpha"
        ))
    .then_some(if matrix || hardware {
        Change::Combined
    } else {
        Change::Video
    })
}

#[cfg(test)]
pub(in crate::process::media_session) fn exercise() {
    const START: &str = "[info] Output #0, matroska, to 'internal.mkv':\r\n";
    const GRAPH: &str = "[vf#0:0 @ 000001acdef12345] [info] Reconfiguring filter graph because ";
    const VIDEO: &str =
        "video parameters changed to yuv420p(tv, bt709), 160x128, unspecified alpha";
    let pressure = "[info] Fixed ordinary diagnostic\r\n".repeat(7000);
    let changed = format!("{GRAPH}{VIDEO}\r\n");
    let transcript = format!("{pressure}{START}{changed}{pressure}");
    let line_end = (pressure.len() + START.len() + changed.len()) as u64;
    for width in [1, 7, 511, 512, 8192] {
        let mut scan = Scan::default();
        for bytes in transcript.as_bytes().chunks(width) {
            scan.feed(bytes);
        }
        assert_eq!(
            scan.finished(),
            Finding::Changed {
                kind: Change::Video,
                line_end
            }
        );
    }
    assert!(transcript.len() - line_end as usize > 4096);
    let scan = |transcript: String| {
        let mut observer = Scan::default();
        observer.feed(transcript.as_bytes());
        observer.finished()
    };
    for content in [
        format!("{START}    Comment : {changed}"),
        format!("{START}{}", changed.replace("vf#0:0", "vf#0:1")),
        format!("{START}{}", changed.replace("[info]", "[debug]")),
        format!("{START}{}", "z".repeat(MAX_LINE + 64)),
    ] {
        assert_eq!(scan(content), Finding::Stable);
    }
    for content in [
        String::new(),
        format!("{changed}{START}"),
        format!("{START}{}", changed.trim_end()),
        format!(
            "{START}{}",
            changed.replace("000001acdef12345", "0x7ffab20")
        ),
        format!("{START}{GRAPH}{VIDEO}, left chroma\n"),
        format!("{START}{GRAPH}{}\n", "z".repeat(MAX_LINE)),
    ] {
        assert_eq!(scan(content), Finding::Unverified);
    }
    assert_eq!(
        reason(" because display matrix changed"),
        Some(Change::DisplayMatrix)
    );
    assert_eq!(
        reason(" because hwaccel changed"),
        Some(Change::HardwareFrames)
    );
    assert_eq!(
        reason(&format!(
            " because {VIDEO}, display matrix changed, hwaccel changed"
        )),
        Some(Change::Combined)
    );
    assert_eq!(
        reason(
            " because video parameters changed to yuvj420p(pc, smpte170m), 192x128, unspecified alpha"
        ),
        Some(Change::Video)
    );

    let valid = [
        "-v",
        "repeat+level+info",
        "-reinit_filter:0",
        "1",
        "-drop_changed:0",
        "0",
        "-i",
        "fd:",
        "-map",
        "0:0",
    ]
    .map(String::from);
    assert!(matches_reviewed_options(&valid));
    for (index, invalid) in [
        (1, "error"),
        (2, "-reinit_filter:1"),
        (3, "0"),
        (5, "1"),
        (9, "0:1"),
    ] {
        let mut changed = valid.clone();
        changed[index] = invalid.into();
        assert!(!matches_reviewed_options(&changed));
    }
    for unwanted in [
        "-loglevel",
        "-reinit_filter",
        "-drop_changed",
        "-v",
        "-map",
        "-i",
    ] {
        let mut duplicated = valid.to_vec();
        duplicated.extend([unwanted.into(), "0".into()]);
        assert!(!matches_reviewed_options(&duplicated));
    }

    let closure = NativeNvidiaClosure {
        job_id: "fixed-job".into(),
        plan_sha256: "1".repeat(64),
        active_processes: 0,
        outputs_joined: true,
        coordinator_joined: true,
        reservation_released: true,
        native_cancellation: false,
    };
    let output = || {
        Ok(RunOutput {
            stdout: Vec::new(),
            stderr_tail: String::new(),
            exit_code: Some(0),
            diagnostic_bytes: 0,
        })
    };
    let receipt = Receipt::default();
    assert_eq!(
        receipt.invalidate(output(), &closure, 0).unwrap_err().code,
        "FILTER_DIAGNOSTIC_UNVERIFIED"
    );
    let mut scanned = Scan::default();
    scanned.feed(transcript.as_bytes());
    receipt.close(scanned);
    assert_eq!(
        receipt
            .invalidate(output(), &closure, transcript.len() as u64)
            .unwrap_err()
            .code,
        "INPUT_FORMAT_CHANGED"
    );
    for (native, expected) in [
        ("PROCESS_FAILED", "INPUT_FORMAT_CHANGED"),
        ("CANCELLED", "CANCELLED"),
        ("PROCESS_TIMEOUT", "PROCESS_TIMEOUT"),
        ("GPU_RESERVATION_UNCERTAIN", "GPU_RESERVATION_UNCERTAIN"),
    ] {
        assert_eq!(
            receipt
                .invalidate(
                    Err(DomainError::new(native, "test-native-result")),
                    &closure,
                    line_end
                )
                .unwrap_err()
                .code,
            expected
        );
    }
    let stable = Receipt::default();
    let mut scanned = Scan::default();
    scanned.feed(START.as_bytes());
    stable.close(scanned);
    assert!(
        stable
            .invalidate(output(), &closure, START.len() as u64)
            .is_ok()
    );
}
