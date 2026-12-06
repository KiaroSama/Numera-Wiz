//! Run FFmpeg's actual scope filters on one immutable 8-bit monitor frame.
use super::{Listing, identities, listing};
use crate::{Engine, blocking};
use nw_domain::{
    DomainError, Result, preview,
    projects::hash,
    scopes::{ScopeKind, SignalProfile},
};
use nw_platform::process;
use std::{
    io::{Seek, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

pub struct RenderedScope {
    pub rgba: Vec<u8>,
    pub graph_sha256: String,
    pub monitor_rgba_sha256: String,
}

pub(super) const BT709_MONITOR_INPUT: &str =
    "scale=in_range=pc:out_range=tv:out_color_matrix=bt709,format=yuv444p";

pub(super) struct ScopePass<'a> {
    pub graph: &'a str,
    pub output: &'a [&'a str],
    pub filters: &'a [&'a str],
    pub max_stdout: usize,
}

pub(super) struct ProcessedMonitor {
    pub stdout: Vec<u8>,
    pub graph_sha256: String,
    pub monitor_rgba_sha256: String,
}

impl Engine {
    pub async fn monitor_scope(
        &self,
        pixels: Vec<u8>,
        kind: ScopeKind,
        scratch: PathBuf,
        cancel: CancellationToken,
    ) -> Result<RenderedScope> {
        let (name, options) = match kind {
            ScopeKind::LumaHistogram => (
                "histogram",
                "level_height=128:scale_height=0:display_mode=overlay:levels_mode=linear:components=1",
            ),
            ScopeKind::LumaWaveform => (
                "waveform",
                "mode=column:display=overlay:components=1:scale=digital:graticule=none:mirror=1",
            ),
            ScopeKind::RgbParade => (
                "waveform",
                "mode=column:display=parade:components=7:scale=digital:graticule=none:mirror=1:filter=lowpass:intensity=1",
            ),
            ScopeKind::ChromaVectorscope => (
                "vectorscope",
                "mode=gray:x=1:y=2:graticule=none:intensity=1",
            ),
        };
        let (width, height) = kind.dimensions();
        let (input, output) = match kind.signal_profile() {
            SignalProfile::MonitorRgb8FullRange => (
                "scale=in_range=pc:out_range=pc,format=gbrp",
                "in_range=pc:out_range=pc",
            ),
            SignalProfile::MonitorRgb8ToBt709Limited => (
                BT709_MONITOR_INPUT,
                "in_color_matrix=bt709:in_range=tv:out_range=pc",
            ),
        };
        let filter = format!(
            "{input},{name}={options},scale={width}:{height}:flags=area:{output},format=rgba"
        );
        let result = self
            .process_scope_monitor(
                pixels,
                ScopePass {
                    graph: &filter,
                    output: &[
                        "-threads", "1", "-c:v", "rawvideo", "-pix_fmt", "rgba", "-f", "rawvideo",
                        "pipe:1",
                    ],
                    filters: &["scale", "format", name],
                    max_stdout: kind.rgba_bytes(),
                },
                scratch,
                cancel,
            )
            .await?;
        if result.stdout.len() != kind.rgba_bytes() {
            return Err(DomainError::new(
                "FRAME_UNAVAILABLE",
                "Incomplete signal scope raster",
            ));
        }
        Ok(RenderedScope {
            rgba: result.stdout,
            graph_sha256: result.graph_sha256,
            monitor_rgba_sha256: result.monitor_rgba_sha256,
        })
    }

    pub(super) async fn process_scope_monitor(
        &self,
        pixels: Vec<u8>,
        pass: ScopePass<'_>,
        scratch: PathBuf,
        cancel: CancellationToken,
    ) -> Result<ProcessedMonitor> {
        if pixels.len() != preview::RGBA_BYTES {
            return Err(DomainError::new(
                "FRAME_UNAVAILABLE",
                "Incomplete monitor frame",
            ));
        }
        let available = listing(self, "-filters", Listing::Filters, cancel.clone()).await?;
        if let Some(missing) = pass.filters.iter().find(|name| !available.contains(**name)) {
            return Err(DomainError::new(
                "COMPONENT_UNAVAILABLE",
                format!("Selected FFmpeg lacks the {missing} scope filter"),
            ));
        }
        let raster = format!("{}x{}", preview::WIDTH, preview::HEIGHT);
        let args = [
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-xerror",
            "-max_alloc",
            "67108864",
            "-filter_threads",
            "1",
            "-protocol_whitelist",
            "fd",
            "-f",
            "rawvideo",
            "-video_size",
            &raster,
            "-pixel_format",
            "rgba",
            "-framerate",
            "1",
            "-i",
            "fd:",
            "-map",
            "0:v:0",
            "-vf",
            pass.graph,
            "-frames:v",
            "1",
        ]
        .into_iter()
        .chain(pass.output.iter().copied())
        .map(str::to_owned)
        .collect::<Vec<_>>();
        let graph = serde_json::to_vec(&args).map_err(|_| {
            DomainError::new(
                "SERIALIZATION_FAILED",
                "Signal scope graph identity is unavailable",
            )
        })?;
        let monitor_rgba_sha256 = hash(&pixels);
        let input = blocking(move || {
            let root = nw_platform::security::private_directory(&scratch)?;
            let mut file = tempfile::tempfile_in(root).map_err(crate::io_error)?;
            file.write_all(&pixels).map_err(crate::io_error)?;
            file.rewind().map_err(crate::io_error)?;
            Ok(file)
        })
        .await?;
        let ticket = self.process_budget.acquire(&cancel).await?;
        if let Err(error) = identities(self, cancel.clone()).await {
            return ticket.finish(Err(error));
        }
        let output = ticket.finish(
            process::run_readonly(
                Path::new(&self.ffmpeg.path),
                &args,
                Duration::from_secs(7),
                pass.max_stdout,
                input,
                cancel.clone(),
            )
            .await,
        )?;
        identities(self, cancel).await?;
        Ok(ProcessedMonitor {
            stdout: output.stdout,
            graph_sha256: hash(&graph),
            monitor_rgba_sha256,
        })
    }
}
