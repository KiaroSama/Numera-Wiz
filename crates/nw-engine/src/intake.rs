//! Held source registration and media probe interpretation.
use super::{Engine, admission, blocking, media};
use nw_domain::{
    DomainError, Result,
    mux::{Stream, StreamKind},
    records::{Asset, MediaProbe},
};
use nw_platform::files;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub(super) fn metadata_probe_arguments(demuxer: &str) -> Vec<String> {
    let mut args = [
        "-v",
        "error",
        "-max_alloc",
        "67108864",
        "-probesize",
        "5242880",
        "-analyzeduration",
        "5000000",
        "-show_streams",
        "-show_format",
        "-show_chapters",
        "-show_data_hash",
        "sha256",
        "-of",
        "json=string_validation=fail",
    ]
    .map(String::from)
    .to_vec();
    let still_codec = admission::still_codec(demuxer);
    if still_codec.is_some() {
        // Both image-pipe demuxers can carry multiple images. Stop at the
        // second packet and require exactly one fully decoded frame.
        args.extend(
            [
                "-read_intervals",
                "%+#2",
                "-count_packets",
                "-count_frames",
                "-threads",
                "1",
                "-max_pixels",
                admission::MAX_STILL_PIXELS,
                "-err_detect",
                "crccheck+explode",
            ]
            .map(String::from),
        );
    }
    args.extend(admission::options(demuxer));
    args.extend(["-i".into(), "fd:".into()]);
    args
}

impl Engine {
    pub async fn probe(&self, path: &Path, cancel: CancellationToken) -> Result<MediaProbe> {
        self.probe_with_policy(
            path,
            nw_domain::execution::CleanupLimits::default().probe,
            cancel,
        )
        .await
    }
    pub async fn probe_with_policy(
        &self,
        path: &Path,
        deadline: nw_domain::execution::DeadlinePolicy,
        cancel: CancellationToken,
    ) -> Result<MediaProbe> {
        deadline.duration()?;
        let canonical = files::source_path(path)?;
        if path.is_absolute() && canonical != path {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "Admitted probe source now resolves to another native location",
            ));
        }
        let admission_cancel = cancel.clone();
        let input = blocking(move || admission::open(&canonical, &admission_cancel)).await?;
        self.probe_input(input, deadline, cancel).await
    }
    pub(super) async fn probe_input(
        &self,
        input: admission::Input,
        deadline: nw_domain::execution::DeadlinePolicy,
        cancel: CancellationToken,
    ) -> Result<MediaProbe> {
        self.probe_input_with_time(input, deadline, None, cancel)
            .await
    }

    pub(super) async fn probe_input_with_time(
        &self,
        input: admission::Input,
        deadline: nw_domain::execution::DeadlinePolicy,
        remaining: Option<&(dyn Fn() -> Result<Duration> + Sync)>,
        cancel: CancellationToken,
    ) -> Result<MediaProbe> {
        let args = metadata_probe_arguments(input.demuxer);
        let still_codec = admission::still_codec(input.demuxer);
        let probe_path = Path::new(&self.ffprobe.path);
        let output_limit = 4 * 1024 * 1024;
        let result = if let Some(remaining) = remaining {
            let policy_cap = deadline.duration()?;
            let (ticket, left) = self
                .process_budget
                .acquire_with_time(&cancel, remaining)
                .await?;
            let left = policy_cap.map_or(left, |cap| cap.min(left));
            ticket.finish(
                nw_platform::process::run_readonly(
                    probe_path,
                    &args,
                    left,
                    output_limit,
                    input.file,
                    cancel,
                )
                .await,
            )?
        } else {
            let ticket = self.process_budget.acquire(&cancel).await?;
            ticket.finish(
                nw_platform::process::run_readonly_with_policy(
                    probe_path,
                    &args,
                    deadline,
                    output_limit,
                    input.file,
                    cancel,
                )
                .await,
            )?
        };
        let value: Value = serde_json::from_slice(&result.stdout)
            .map_err(|e| DomainError::new("INVALID_PROBE", e.to_string()))?;
        let mut probe = parse_probe(value)?;
        if let Some(codec) = still_codec {
            let [stream] = probe.streams.as_slice() else {
                return Err(invalid_still_probe());
            };
            let details = &probe.stream_details[&stream.index];
            let is_tiff = input.demuxer == "tiff_pipe";
            let packets_ok = if is_tiff {
                details["nb_read_packets"]
                    .as_str()
                    .and_then(|s| s.parse::<u64>().ok())
                    .is_some_and(|n| n >= 1)
            } else {
                details["nb_read_packets"] == "1"
            };
            let stderr_ok = result.stderr_tail.is_empty() || is_tiff;
            if !stderr_ok
                || probe.format != input.demuxer
                || stream.index != 0
                || stream.kind != StreamKind::Video
                || stream.codec != codec
                || stream.attached_picture()
                || !packets_ok
                || details["nb_read_frames"] != "1"
                || details["width"].as_u64().unwrap_or(0) == 0
                || details["height"].as_u64().unwrap_or(0) == 0
            {
                return Err(invalid_still_probe());
            }
            probe.container_duration = None;
            probe.verification_scope = "One complete still picture decoded with a synthetic demuxer clock and unspecified playback duration".into();
        }
        probe.probe_timeout = Some(deadline);
        Ok(probe)
    }
    pub async fn register(
        &self,
        path: PathBuf,
        creator: String,
        cancel: CancellationToken,
    ) -> Result<Asset> {
        self.register_with_policy(
            path,
            creator,
            nw_domain::execution::CleanupLimits::default().probe,
            cancel,
        )
        .await
    }
    pub async fn register_with_policy(
        &self,
        path: PathBuf,
        creator: String,
        deadline: nw_domain::execution::DeadlinePolicy,
        cancel: CancellationToken,
    ) -> Result<Asset> {
        deadline.duration()?;
        let stamp = blocking(move || {
            let path = if path.is_absolute() {
                path
            } else {
                files::source_path(&path)?
            };
            files::SourceStamp::capture_resolved(&path)
        })
        .await?;
        self.register_held_with_policy(stamp, creator, deadline, 256 * 1024 * 1024 * 1024, cancel)
            .await
            .map(|(asset, _)| asset)
    }
    /// Consume a held, authorized source sequentially for hashes, admission and fd-only probing.
    /// The returned lease remains available for acceptance-time physical/path revalidation.
    pub async fn register_held_with_policy(
        &self,
        stamp: files::SourceStamp,
        creator: String,
        deadline: nw_domain::execution::DeadlinePolicy,
        maximum_source_bytes: u64,
        cancel: CancellationToken,
    ) -> Result<(Asset, files::SourceStamp)> {
        deadline.duration()?;
        let token = cancel.clone();
        let (initial, stamp) = blocking(move || {
            let identity = stamp.identity_with_limit(&token, maximum_source_bytes)?;
            stamp.revalidate()?;
            Ok((identity, stamp))
        })
        .await?;
        let admission_cancel = cancel.clone();
        let (input, stamp) = blocking(move || {
            let input = admission::from_file(stamp.try_clone_file()?, &admission_cancel)?;
            stamp.revalidate()?;
            Ok((input, stamp))
        })
        .await?;
        let probe = self.probe_input(input, deadline, cancel.clone()).await?;
        let expected = initial.clone();
        let (source_object, stamp) = blocking(move || {
            if stamp.identity_with_limit(&cancel, maximum_source_bytes)? != expected {
                return Err(DomainError::new(
                    "SOURCE_CHANGED",
                    "Reviewed bytes no longer match their identity",
                ));
            }
            Ok((stamp.object_identity()?, stamp))
        })
        .await?;
        Ok((
            Asset {
                source_object: Some(source_object),
                display_name: String::new(),
                id: Uuid::new_v4().to_string(),
                creator,
                identity: initial,
                probe,
            },
            stamp,
        ))
    }
}

fn parse_tags(value: &Value) -> BTreeMap<String, String> {
    value
        .as_object()
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.to_lowercase(), s.into())))
                .collect()
        })
        .unwrap_or_default()
}
fn invalid_still_probe() -> DomainError {
    DomainError::new(
        "INVALID_PROBE",
        "Still source must decode to exactly one complete picture within the admitted limits",
    )
}

pub fn parse_probe(value: Value) -> Result<MediaProbe> {
    let format = value["format"]["format_name"]
        .as_str()
        .ok_or_else(|| DomainError::new("INVALID_PROBE", "Missing container format"))?
        .to_owned();
    let movie = matches!(format.as_str(), "mov" | "mov,mp4,m4a,3gp,3g2,mj2");
    let rows = value["streams"]
        .as_array()
        .ok_or_else(|| DomainError::new("INVALID_PROBE", "Probe did not return stream records"))?;
    if rows.is_empty() || rows.len() > 256 {
        return Err(DomainError::new(
            "RESOURCE_LIMIT",
            "Probe must contain 1-256 streams",
        ));
    }
    let mut streams = Vec::new();
    for row in rows {
        let index = row["index"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| DomainError::new("INVALID_PROBE", "Invalid source index"))?;
        let kind = match row["codec_type"].as_str().unwrap_or("") {
            "video" => StreamKind::Video,
            "audio" => StreamKind::Audio,
            "subtitle" => StreamKind::Subtitle,
            "attachment" => StreamKind::Attachment,
            "data" => StreamKind::Data,
            _ => StreamKind::Unknown,
        };
        let dispositions = row["disposition"]
            .as_object()
            .map(|m| {
                m.iter()
                    .filter(|(_, v)| v.as_i64() == Some(1))
                    .map(|(k, _)| k.clone())
                    .collect::<BTreeSet<_>>()
            })
            .unwrap_or_default();
        streams.push(Stream {
            index,
            kind,
            codec: row["codec_name"].as_str().unwrap_or("unknown").into(),
            tags: {
                let mut tags = parse_tags(&row["tags"]);
                if movie
                    && !tags.contains_key("title")
                    && let Some(name) = tags.remove("name")
                {
                    tags.insert("title".into(), name);
                }
                tags
            },
            dispositions,
        });
    }

    Ok(MediaProbe {
        probe_timeout: None,
        stream_details: rows
            .iter()
            .map(|row| {
                (
                    row["index"].as_u64().unwrap_or(u64::MAX) as u32,
                    row.clone(),
                )
            })
            .collect(),
        streams,
        format,
        container_duration: value["format"]["duration"]
            .as_str()
            .and_then(|text| media::verification::decimal_time(text).ok()),
        global_tags: parse_tags(&value["format"]["tags"]),
        chapters: value
            .get("chapters")
            .cloned()
            .unwrap_or_else(|| serde_json::json!([])),
        verification_scope: if movie {
            "Bounded metadata probe; not a full decode or packet scan. Unambiguous MOV/MP4 stream name is the canonical title; exact raw tags remain in stream_details."
        } else {
            "Bounded metadata probe; not a full decode or packet scan"
        }.into(),
    })
}

pub(super) fn registered_object(
    asset: &Asset,
) -> Result<&nw_domain::records::NativeObjectIdentity> {
    let object = asset.source_object.as_ref().ok_or_else(|| {
        DomainError::new(
            "INVALID_PLAN",
            "Register the source again to capture its original native object identity",
        )
    })?;
    if object.schema_version != 1 {
        return Err(DomainError::new(
            "INVALID_PLAN",
            "The native object identity version is not supported",
        ));
    }
    Ok(object)
}
