//! Decode the bounded numeric metadata written by FFmpeg's signalstats filter.
use super::signal_scopes::{BT709_MONITOR_INPUT, ScopePass};
use crate::Engine;
use nw_domain::{
    DomainError, Result,
    scopes::{CodeLevels, SignalStatistics},
};
use std::{collections::BTreeMap, path::PathBuf};
use tokio_util::sync::CancellationToken;

const MAX_METADATA: usize = 4096;
const PREFIX: &str = "lavfi.signalstats.";
const LEVEL_KEYS: [&str; 15] = [
    "YMIN", "YLOW", "YAVG", "YHIGH", "YMAX", "UMIN", "ULOW", "UAVG", "UHIGH", "UMAX", "VMIN",
    "VLOW", "VAVG", "VHIGH", "VMAX",
];

pub struct MeasuredSignal {
    pub statistics: SignalStatistics,
    pub graph_sha256: String,
    pub monitor_rgba_sha256: String,
}

fn invalid_metadata() -> DomainError {
    DomainError::new(
        "INVALID_SIGNAL_STATISTICS",
        "Invalid single-frame FFmpeg signal statistics metadata",
    )
}

pub(super) fn parse_statistics(bytes: &[u8]) -> Result<SignalStatistics> {
    let statistics = parse_statistics_frame(bytes, 0)?;
    statistics.validate()?;
    Ok(statistics)
}

pub(super) fn parse_statistics_frame(bytes: &[u8], ordinal: usize) -> Result<SignalStatistics> {
    if bytes.len() > MAX_METADATA {
        return Err(invalid_metadata());
    }
    let mut lines = std::str::from_utf8(bytes)
        .map_err(|_| invalid_metadata())?
        .lines();
    let frame = lines.next().ok_or_else(invalid_metadata)?;
    let observed_ordinal = frame
        .split_ascii_whitespace()
        .next()
        .and_then(|field| field.strip_prefix("frame:"))
        .and_then(|value| value.parse::<usize>().ok());
    if observed_ordinal != Some(ordinal) {
        return Err(invalid_metadata());
    }
    let mut fields = BTreeMap::new();
    for line in lines.filter(|line| !line.is_empty()) {
        let (key, value) = line
            .strip_prefix(PREFIX)
            .and_then(|record| record.split_once('='))
            .ok_or_else(invalid_metadata)?;
        if LEVEL_KEYS.contains(&key)
            && (value.is_empty() || value.len() > 24 || fields.insert(key, value).is_some())
        {
            return Err(invalid_metadata());
        }
    }
    let levels = |component| -> Result<CodeLevels> {
        let field = |suffix| {
            fields
                .get(format!("{component}{suffix}").as_str())
                .copied()
                .ok_or_else(invalid_metadata)
        };
        let code = |suffix| field(suffix)?.parse::<u8>().map_err(|_| invalid_metadata());
        Ok(CodeLevels {
            min: code("MIN")?,
            p10: code("LOW")?,
            mean: field("AVG")?
                .parse::<f64>()
                .map_err(|_| invalid_metadata())?,
            p90: code("HIGH")?,
            max: code("MAX")?,
        })
    };
    Ok(SignalStatistics {
        y: levels('Y')?,
        cb: levels('U')?,
        cr: levels('V')?,
    })
}

impl Engine {
    pub async fn monitor_signal_statistics(
        &self,
        pixels: Vec<u8>,
        scratch: PathBuf,
        cancel: CancellationToken,
    ) -> Result<MeasuredSignal> {
        let filter =
            format!("{BT709_MONITOR_INPUT},signalstats,metadata=mode=print:file=-:direct=1");
        let result = self
            .process_scope_monitor(
                pixels,
                ScopePass {
                    graph: &filter,
                    output: &["-threads", "1", "-c:v", "rawvideo", "-f", "null", "-"],
                    filters: &["scale", "format", "signalstats", "metadata"],
                    max_stdout: MAX_METADATA,
                },
                scratch,
                cancel,
            )
            .await?;
        Ok(MeasuredSignal {
            statistics: parse_statistics(&result.stdout)?,
            graph_sha256: result.graph_sha256,
            monitor_rgba_sha256: result.monitor_rgba_sha256,
        })
    }
}
