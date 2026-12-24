//! Decode the admitted browser program rendition from its verified local file handle.
use super::{Engine, identities, normalized_pair::presentation::NativePreviewProfile};
use nw_domain::{
    DomainError, Result, preview::program_delivery::program_audio_boundary, projects::grid_tick,
};
use nw_platform::{
    download::VerifiedProgramInput,
    files::io_error,
    process::{self, AsyncChunkSink, StreamLimits},
};
use serde_json::Value;
use std::{io::Seek, path::Path, time::Duration};
use tokio_util::sync::CancellationToken;

const PROBE_SECONDS: u64 = 12;
const MUX_OVERHEAD: u64 = 8 * 1024 * 1024;
const INPUT_OPTIONS: &[&str] = &[
    "-max_alloc",
    "67108864",
    "-probesize",
    "2097152",
    "-analyzeduration",
    "5000000",
    "-protocol_whitelist",
    "fd",
    "-format_whitelist",
    "mov",
    "-f",
    "mov",
    "-i",
    "fd:",
];

impl Engine {
    /// Run the same bounded native presentation parser on a downloaded program.
    pub async fn decode_verified_program(
        &self,
        input: VerifiedProgramInput,
        profile: NativePreviewProfile,
        sink: Box<dyn AsyncChunkSink>,
        cancel: CancellationToken,
    ) -> Result<()> {
        let frame_bytes = profile.validate_retained()? as u64;
        let duration = profile.range.end.checked_sub(profile.range.start)?;
        let frames = grid_tick(duration, profile.frame_rate)?;
        let samples = if profile.audio {
            program_audio_boundary(profile.range)?.sample_frames
        } else {
            0
        };
        let max_bytes = frames * frame_bytes + samples * 8 + MUX_OVERHEAD;
        if max_bytes > process::MAX_VERIFIED_STREAM_BYTES {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Decoded program exceeds its presentation budget",
            ));
        }
        let mut input = input.into_file();
        identities(self, cancel.clone()).await?;
        let probe_args = [
            "-v",
            "error",
            "-show_streams",
            "-show_entries",
            "stream=index,codec_name,codec_type,width,height,pix_fmt,sample_rate,channels",
            "-of",
            "json",
        ]
        .into_iter()
        .chain(INPUT_OPTIONS.iter().copied())
        .map(str::to_owned)
        .collect::<Vec<_>>();
        let probe_input = input.try_clone().map_err(io_error)?;
        let ticket = self.process_budget.acquire(&cancel).await?;
        let probe = process::run_readonly(
            Path::new(&self.ffprobe.path),
            &probe_args,
            Duration::from_secs(PROBE_SECONDS),
            16 * 1024,
            probe_input,
            cancel.clone(),
        )
        .await;
        let probe = ticket.finish(probe)?;
        validate_profile(&probe.stdout, profile)?;
        input.rewind().map_err(io_error)?;

        let mut args = decode_args(profile, samples);
        if let Some((backend, policy, _)) = self.active_gpu_for_playback() {
            crate::gpu_accel::decode::splice_hwaccel_before_input(
                &mut args, backend, "h264", &policy, false,
            );
        }
        identities(self, cancel.clone()).await?;
        let ticket = self.process_budget.acquire(&cancel).await?;
        let whole_seconds = duration.numerator() / duration.denominator();
        let has_fraction = duration.numerator() % duration.denominator() != 0;
        let seconds = whole_seconds as u64 + u64::from(has_fraction);
        let result = process::stream_readonly_with_sink(
            Path::new(&self.ffmpeg.path),
            &args,
            Duration::from_secs(seconds + 30),
            StreamLimits {
                stdout_bytes: max_bytes,
                stderr_bytes: 4096,
            },
            input,
            sink,
            cancel.clone(),
        )
        .await;
        ticket.finish(result)?;
        identities(self, cancel).await
    }
}

pub(super) fn invalid_profile() -> DomainError {
    DomainError::new(
        "INVALID_PROGRAM_PREVIEW",
        "The verified program does not contain the admitted AVC picture and AAC sound",
    )
}

pub(super) fn validate_profile(bytes: &[u8], profile: NativePreviewProfile) -> Result<()> {
    let value: Value = serde_json::from_slice(bytes).map_err(|_| invalid_profile())?;
    let rows = value["streams"].as_array().ok_or_else(invalid_profile)?;
    let [picture, sound] = rows.as_slice() else {
        return Err(invalid_profile());
    };
    if picture["index"] != 0
        || picture["codec_type"] != "video"
        || picture["codec_name"] != "h264"
        || picture["pix_fmt"] != "yuv420p"
        || picture["width"] != profile.width
        || picture["height"] != profile.height
        || sound["index"] != 1
        || sound["codec_type"] != "audio"
        || sound["codec_name"] != "aac"
        || sound["sample_rate"] != "48000"
        || sound["channels"] != 2
    {
        return Err(invalid_profile());
    }
    Ok(())
}

pub(super) fn decode_args(profile: NativePreviewProfile, samples: u64) -> Vec<String> {
    let max_pixels = if profile.width * profile.height > 131_072 {
        "1048576"
    } else {
        "131072"
    };
    let mut args = [
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-xerror",
        "-threads",
        "1",
        "-max_pixels",
        max_pixels,
    ]
    .into_iter()
    .chain(INPUT_OPTIONS.iter().copied())
    .map(str::to_owned)
    .collect::<Vec<_>>();
    args.extend([
        "-map".into(), "0:v:0".into(),
        "-vf".into(), "setpts=PTS-STARTPTS,scale=iw:ih:flags=lanczos:in_color_matrix=bt709:in_range=limited:out_range=full,format=rgba".into(),
    ]);
    args.extend(
        [
            "-c:v",
            "rawvideo",
            "-threads:v",
            "1",
            "-pix_fmt",
            "rgba",
            "-fps_mode:v",
            "passthrough",
            "-enc_time_base:v",
            "filter",
        ]
        .map(str::to_owned),
    );
    if profile.audio {
        args.extend([
            "-map".into(),
            "0:a:0".into(),
            "-af".into(),
            format!("atrim=end_sample={samples},asetpts=N/SR/TB"),
        ]);
        args.extend(
            [
                "-c:a",
                "pcm_f32le",
                "-ar",
                "48000",
                "-ac",
                "2",
                "-bsf:a",
                "pcm_rechunk=n=480:p=0",
            ]
            .map(str::to_owned),
        );
    } else {
        args.push("-an".into());
    }
    args.extend(
        [
            "-map_metadata",
            "-1",
            "-map_chapters",
            "-1",
            "-avoid_negative_ts",
            "disabled",
            "-f",
            "nut",
            "-write_index",
            "0",
            "-syncpoints",
            "default",
            "pipe:1",
        ]
        .map(str::to_owned),
    );
    args
}
