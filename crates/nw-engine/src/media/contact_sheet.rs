//! Decode and verify the full bounded picture cadence before publishing sample pixels.
use super::{identities, preview::frame_timings};
use crate::{Engine, admission, blocking};
use nw_domain::{
    DomainError, Result,
    contact_sheet::{
        Export, HEIGHT, Input, MAX_INLINE_BYTES, PERCENTAGES, Sample, THUMB_HEIGHT, THUMB_WIDTH,
        WIDTH,
    },
    mux::StreamKind,
    records::Asset,
};
use nw_platform::{files::SourceStamp, process};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

const THUMB_BYTES: usize = THUMB_WIDTH * THUMB_HEIGHT * 4;
const CAPTURE_BYTES: usize = PERCENTAGES.len() * THUMB_BYTES;

fn sample_graph(samples: &[Sample]) -> String {
    let select = samples
        .iter()
        .map(|sample| format!("eq(n,{})", sample.frame_index))
        .collect::<Vec<_>>()
        .join("+");
    format!(
        "showinfo=checksum=0,select='{select}',scale={THUMB_WIDTH}:{THUMB_HEIGHT}:force_original_aspect_ratio=decrease:force_divisible_by=2:reset_sar=1,pad={THUMB_WIDTH}:{THUMB_HEIGHT}:(ow-iw)/2:(oh-ih)/2:black,format=rgba"
    )
}

fn arrange(thumbnails: &[u8]) -> Vec<u8> {
    let mut grid = vec![0; WIDTH * HEIGHT * 4];
    for pixel in grid.as_chunks_mut::<4>().0 {
        *pixel = [0, 0, 0, 255];
    }
    let row_bytes = THUMB_WIDTH * 4;
    for tile in 0..PERCENTAGES.len() {
        for row in 0..THUMB_HEIGHT {
            let source = tile * THUMB_BYTES + row * row_bytes;
            let target = ((tile / 3 * THUMB_HEIGHT + row) * WIDTH + tile % 3 * THUMB_WIDTH) * 4;
            grid[target..target + row_bytes]
                .copy_from_slice(&thumbnails[source..source + row_bytes]);
        }
    }
    grid
}

impl Engine {
    pub async fn source_contact_sheet(
        &self,
        asset: &Asset,
        source: SourceStamp,
        selection: Input,
        scratch: PathBuf,
        cancel: CancellationToken,
    ) -> Result<(Export, SourceStamp)> {
        let clock = selection.clock(asset)?;
        let samples = clock.samples()?;
        let admission::RegisteredInput {
            input,
            source,
            expected,
            length,
        } = admission::registered_stream(
            asset,
            source,
            selection.stream_index,
            StreamKind::Video,
            cancel.clone(),
        )
        .await?;

        let mut args = [
            "-hide_banner",
            "-nostdin",
            "-v",
            "info",
            "-nostats",
            "-xerror",
            "-max_alloc",
            "67108864",
            "-max_pixels",
            "8294400",
            "-threads",
            "1",
            "-filter_threads",
            "1",
            "-copyts",
            "-noautorotate",
        ]
        .map(str::to_owned)
        .to_vec();
        args.extend(input.options());
        args.extend([
            "-i".into(),
            "fd:".into(),
            "-map".into(),
            format!("0:{}", selection.stream_index),
            "-vf".into(),
            sample_graph(&samples),
        ]);
        args.extend(
            [
                "-fps_mode",
                "passthrough",
                "-c:v",
                "rawvideo",
                "-threads",
                "1",
                "-pix_fmt",
                "rgba",
                "-f",
                "rawvideo",
                "pipe:1",
            ]
            .map(str::to_owned),
        );

        let ticket = self.process_budget.acquire(&cancel).await?;
        if let Err(error) = identities(self, cancel.clone())
            .await
            .and_then(|()| source.revalidate())
        {
            return ticket.finish(Err(error));
        }
        let gpu_candidate = self
            .active_gpu_for_decode()
            .and_then(|(backend, policy, _)| {
                let codec = asset
                    .probe
                    .streams
                    .iter()
                    .find(|s| s.index == selection.stream_index)
                    .map(|s| s.codec.as_str())
                    .unwrap_or_default();
                let mut candidate = args.clone();
                if crate::gpu_accel::decode::splice_hwaccel_before_input(
                    &mut candidate,
                    backend,
                    codec,
                    &policy,
                    false,
                ) {
                    Some((candidate, policy.allow_cpu_fallback))
                } else {
                    None
                }
            });
        let decoded = if let Some((candidate, allow_fallback)) = gpu_candidate {
            let retry_file = allow_fallback
                .then(|| input.file.try_clone().ok())
                .flatten();
            let gpu_res = process::run_readonly(
                Path::new(&self.ffmpeg.path),
                &candidate,
                Duration::from_secs(12),
                CAPTURE_BYTES,
                input.file,
                cancel.clone(),
            )
            .await;
            match (gpu_res, retry_file) {
                (Ok(out), _) => Ok(out),
                (Err(_), Some(mut cpu_file)) => {
                    use std::io::Seek;
                    let _ = cpu_file.rewind();
                    tracing::debug!("GPU contact sheet decode failed; falling back to CPU");
                    process::run_readonly(
                        Path::new(&self.ffmpeg.path),
                        &args,
                        Duration::from_secs(12),
                        CAPTURE_BYTES,
                        cpu_file,
                        cancel.clone(),
                    )
                    .await
                }
                (Err(err), None) => Err(err),
            }
        } else {
            process::run_readonly(
                Path::new(&self.ffmpeg.path),
                &args,
                Duration::from_secs(12),
                CAPTURE_BYTES,
                input.file,
                cancel.clone(),
            )
            .await
        };
        let output = ticket.finish(decoded)?;
        if output.stdout.len() != CAPTURE_BYTES || output.diagnostic_bytes > 64 * 1024 {
            return Err(DomainError::new(
                "CONTACT_SHEET_TIMING",
                "The bounded scan did not retain all five images and complete timing",
            ));
        }
        let observed = frame_timings(&output.stderr_tail, 0, clock.frame_count as usize)?;
        let samples = clock.verify_timings(&observed)?;
        let encoded = self
            .encode_rgba_png(
                arrange(&output.stdout),
                (WIDTH, HEIGHT),
                scratch,
                MAX_INLINE_BYTES,
                cancel.clone(),
            )
            .await?;
        let source = blocking(move || {
            if source.identity_with_limit(&cancel, length)? != expected {
                return Err(DomainError::new(
                    "SOURCE_CHANGED",
                    "Registered source changed while measuring contact sheet frames",
                ));
            }
            Ok(source)
        })
        .await?;
        let export = Export::captured(
            selection,
            clock,
            samples,
            asset.identity.sha256.clone(),
            self.ffmpeg.sha256.clone(),
            &encoded.bytes,
        )?;
        Ok((export, source))
    }
}
