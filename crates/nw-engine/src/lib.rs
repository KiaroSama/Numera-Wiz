//! FFmpeg-only media work. Utilities share the same planner and verifier.
mod admission;
mod audio_edit;
mod audio_normalization;
mod avc_export;
mod budget;
mod capabilities;
mod cover_add;
mod cover_edit;
pub mod effect_lowering;
mod execution;
pub mod gpu_accel;
mod intake;
pub mod mandate_media;
mod matroska_encoder;
mod media;
mod media_join;
mod muxing;
mod output_profile;
mod packet_cut;
mod preservation;
mod progress;
mod publication;
mod review;
mod streamhash;
#[cfg(all(windows, target_arch = "x86_64"))]
mod strict_gpu;
mod subrip_extract;
mod subtitle_burn;
mod track_append;
mod video_retime;
mod video_signaling;
mod wave_cues;
pub use avc_export::verified_quality::expected_verified_gpu_mirror_stages;
pub use intake::parse_probe;
use intake::registered_object;
pub use media::execution::{MediaExecutionRequest, MediaObserver};
pub use media::mixed_ffmpeg::{
    MixedProcessLimits, MixedPublishRequest, MixedSignalProof, NativePreviewOutput, ObservedGif,
    StagedMixedInput, VerifiedMixedCandidate,
};
pub use media::normalized_pair::{
    NormalizedWindow,
    presentation::{
        NativePreviewControl, NativePreviewPacket, NativePreviewPipe, NativePreviewProfile,
        NativePreviewStats,
    },
};
pub use media::preview::ObservedPng;
pub use media::{
    BrowserMp4Part, BrowserSegment, MeasuredSignal, RenderedScope, browser_mp4_stream,
};
use muxing::{admit_matroska, lower_remux, lower_with_additions};
use nw_domain::{
    DomainError, Result,
    records::{FileIdentity, Plan},
};
use nw_platform::files::{self, io_error};
#[cfg(any(target_os = "linux", windows))]
pub use progress::queued::JoinedQueuedProgress;
use publication::{
    OutputDestination, PublicationStaging, VerifiedOutput, prepare_owned_staging, publish_output,
};
pub use publication::{
    ReviewedReplacementFencer, ReviewedReplacementRollbackRecorder, expected_file_time_stage,
    output_parent_stamp, revalidate_plan_output, with_reviewed_replacement_fence,
    with_reviewed_replacement_rollback,
};
use std::{future::Future, path::PathBuf, pin::Pin, sync::Arc};
pub use subtitle_burn::expected_native_encode_argv;
use tokio_util::sync::CancellationToken;
pub use wave_cues::inspect_original as inspect_wave_cues;

#[derive(Debug, Clone)]
pub enum ExecutionEvent {
    StagingIntent(nw_domain::records::StagingIntent),
    Prepared(Vec<String>),
    Verifying,
    Fence(nw_domain::access::Publication),
    Published(FileIdentity, String),
    FileTimes {
        artifact: FileIdentity,
        outcome: nw_domain::file_times::FileTimeOutcome,
    },
    Progress(nw_domain::execution::StageProgress),
    RemuxProgress(nw_domain::execution::RemuxProgress),
    NativeNvidiaClosed(nw_domain::execution::NativeNvidiaClosure),
}
pub type Observer =
    Arc<dyn Fn(ExecutionEvent) -> Pin<Box<dyn Future<Output = Result<()>> + Send>> + Send + Sync>;

enum RemuxExecutor {
    Software,
    #[cfg(all(windows, target_arch = "x86_64"))]
    Nvidia(strict_gpu::AuthorizedProcess),
}

#[derive(Clone)]
pub struct Engine {
    pub ffmpeg: FileIdentity,
    pub ffprobe: FileIdentity,
    process_budget: budget::ProcessBudget,
    component_capabilities: Arc<capabilities::ComponentCapabilities>,
    gpu: Arc<gpu_accel::GpuRuntime>,
}
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| DomainError::new("WORKER_FAILED", e.to_string()))?
}
impl Engine {
    pub async fn qualify_media_compiler(
        &self,
        cancel: CancellationToken,
    ) -> Result<nw_domain::media::MediaTools> {
        media::qualify(self, cancel).await
    }
    pub async fn new(ffmpeg: PathBuf, ffprobe: PathBuf) -> Result<Self> {
        let (ffmpeg_id, ffprobe_id) = tokio::try_join!(
            blocking(move || files::identity(&ffmpeg, &CancellationToken::new())),
            blocking(move || files::identity(&ffprobe, &CancellationToken::new())),
        )?;
        Ok(Self {
            ffmpeg: ffmpeg_id,
            ffprobe: ffprobe_id,
            process_budget: budget::ProcessBudget::default(),
            component_capabilities: Arc::default(),
            gpu: Arc::default(),
        })
    }
    pub fn media_process_capacity(&self) -> (usize, usize, usize) {
        self.process_budget.status()
    }
}

pub fn plan_digest(plan: &Plan) -> Result<String> {
    nw_domain::plans::digest(plan)
}

#[cfg(test)]
mod tag_tests {
    use super::*;
    use crate::{
        muxing::{TagScope, verify_output_stream_tags, verify_tags},
        output_profile::OutputProfile,
    };
    use nw_domain::{
        mux::{self, CleanAction},
        records::Asset,
    };
    use std::collections::BTreeMap;
    #[test]
    fn lowering_distinguishes_current_title_projection_from_a_legacy_raw_name_snapshot() {
        let probe = parse_probe(serde_json::json!({
            "format":{"format_name":"mov"},
            "streams":[{"index":0,"codec_type":"video","codec_name":"mpeg4","tags":{"name":"Original label","language":"und"}}]
        })).unwrap();
        let mut source = Asset {
            source_object: None,
            display_name: "source.mov".into(),
            id: "a".into(),
            creator: "owner".into(),
            identity: FileIdentity {
                path: "/source.mov".into(),
                bytes: "1".into(),
                sha256: "0".repeat(64),
            },
            probe,
        };
        let mut resolved = mux::CleanResolution {
            action: CleanAction::Remux,
            streams: source.probe.streams.clone(),
            outcomes: vec![],
            reasons: vec![],
            warnings: vec![],
            preservation: nw_domain::mux::Preservation::default(),
            metadata_patch: None,
            chapter_import: None,
        };
        let current = lower_remux(&source, &resolved, OutputProfile::Matroska).unwrap();
        assert!(
            current
                .windows(2)
                .any(|args| args == ["-metadata:s:0", "name="])
        );
        assert!(
            current
                .windows(2)
                .any(|args| args == ["-metadata:s:0", "title=Original label"])
        );
        let title = source.probe.streams[0].tags.remove("title").unwrap();
        source.probe.streams[0].tags.insert("name".into(), title);
        resolved.streams = source.probe.streams.clone();
        let legacy = lower_remux(&source, &resolved, OutputProfile::Matroska).unwrap();
        assert!(
            !legacy
                .iter()
                .any(|argument| argument == "name=" || argument == "title=Original label")
        );
        assert!(
            legacy
                .windows(2)
                .any(|args| args == ["-map_metadata:s:0", "0:s:0"])
        );
        assert_frozen_append_layout(source);
        media::assert_listing_admission();
    }

    fn assert_frozen_append_layout(mut source: Asset) {
        use nw_domain::track_append::{
            AddedInput, freeze_font_attachment_tail, validate_frozen_output_layout,
        };

        source.probe = parse_probe(serde_json::json!({
            "format":{"format_name":"matroska,webm"},
            "streams":[
                {"index":0,"codec_type":"video","codec_name":"ffv1"},
                {"index":1,"codec_type":"attachment","codec_name":"ttf",
                 "tags":{"filename":"font.ttf","mimetype":"application/x-truetype-font"}}
            ]
        }))
        .unwrap();
        let mut audio = source.clone();
        audio.probe = parse_probe(serde_json::json!({
            "format":{"format_name":"matroska,webm"},
            "streams":[{"index":0,"codec_type":"audio","codec_name":"pcm_s16le"}]
        }))
        .unwrap();
        let additions = [AddedInput {
            tracks: audio.probe.streams.clone(),
            source: audio,
        }];
        let mut legacy =
            mux::resolve(&source.probe.streams, &mux::CleanIntent::preserving_all()).unwrap();
        legacy.action = CleanAction::Remux;
        let mut current = legacy.clone();
        freeze_font_attachment_tail(&mut current, &additions);
        for (frozen, expected) in [
            (legacy, ["0:0", "0:1", "1:0"]),
            (current, ["0:0", "1:0", "0:1"]),
        ] {
            validate_frozen_output_layout(&frozen, &additions).unwrap();
            let argv = lower_with_additions(&source, &frozen, OutputProfile::Matroska, &additions)
                .unwrap();
            let maps: Vec<&str> = argv
                .windows(2)
                .filter(|pair| pair[0] == "-map")
                .map(|pair| pair[1].as_str())
                .collect();
            assert_eq!(maps, expected);
        }
    }

    #[test]
    fn movie_track_name_is_an_exact_title_projection_with_raw_metadata_retained() {
        for format in ["mov,mp4,m4a,3gp,3g2,mj2", "matroska,webm"] {
            let input = serde_json::json!({
                "format":{"format_name":format},
                "streams":[{"index":0,"codec_type":"video","codec_name":"mpeg4","tags":{"name":"Exact mixed-case title"}}]
            });
            let probe = parse_probe(input).unwrap();
            assert_eq!(
                probe.stream_details[&0]["tags"]["name"],
                "Exact mixed-case title"
            );
            if format.starts_with("mov") {
                assert_eq!(
                    probe.streams[0].tags.get("title").unwrap(),
                    "Exact mixed-case title"
                );
                assert!(!probe.streams[0].tags.contains_key("name"));
            } else {
                assert_eq!(
                    probe.streams[0].tags.get("name").unwrap(),
                    "Exact mixed-case title"
                );
                assert!(!probe.streams[0].tags.contains_key("title"));
            }
        }
        let ambiguous = parse_probe(serde_json::json!({
            "format":{"format_name":"mov"},
            "streams":[{"index":0,"codec_type":"video","codec_name":"mpeg4","tags":{"name":"Original name","title":"Separate title"}}]
        })).unwrap();
        assert_eq!(
            ambiguous.streams[0].tags.get("name").unwrap(),
            "Original name"
        );
        assert_eq!(
            ambiguous.streams[0].tags.get("title").unwrap(),
            "Separate title"
        );
    }
    #[test]
    fn mov_mp4_never_borrow_matroska_language_or_duration_exceptions() {
        let empty = BTreeMap::new();
        for profile in [OutputProfile::QuickTimeMpeg4, OutputProfile::IsoMp4Mpeg4] {
            for (key, value) in [("language", "und"), ("duration", "authored duration")] {
                let expected = BTreeMap::from([(key.into(), value.into())]);
                assert!(
                    verify_tags(&expected, &empty, "Stream", TagScope::Stream, profile).is_err()
                );
                assert!(
                    verify_tags(&empty, &expected, "Stream", TagScope::Stream, profile).is_err()
                );
            }
        }
        let expected = mux::Stream {
            index: 0,
            kind: mux::StreamKind::Audio,
            codec: "aac".into(),
            tags: BTreeMap::from([("language".into(), "fas".into())]),
            dispositions: Default::default(),
        };
        let primary_time = "2024-01-02T03:04:05.000000Z";
        let other_time = "2023-07-06T14:30:00.000000Z";
        let avc = OutputProfile::IsoMp4AvcAppend;
        let mut observed = expected.clone();
        observed
            .tags
            .insert("creation_time".into(), primary_time.into());
        assert!(verify_output_stream_tags(&expected, &observed, avc, Some(primary_time)).is_ok());
        assert!(verify_output_stream_tags(&expected, &observed, avc, None).is_err());
        assert!(verify_output_stream_tags(&expected, &observed, avc, Some(other_time)).is_err());
        assert!(
            verify_output_stream_tags(
                &expected,
                &observed,
                OutputProfile::IsoMp4Mpeg4,
                Some(primary_time),
            )
            .is_err()
        );
        let mut authored = expected.clone();
        authored
            .tags
            .insert("creation_time".into(), other_time.into());
        assert!(verify_output_stream_tags(&authored, &observed, avc, Some(primary_time)).is_err());
        assert!(verify_output_stream_tags(&authored, &authored, avc, Some(primary_time)).is_ok());
        observed.tags.insert("comment".into(), "unexpected".into());
        assert!(verify_output_stream_tags(&expected, &observed, avc, Some(primary_time)).is_err());
    }
    #[test]
    fn only_matroska_undefined_stream_language_has_the_declared_omission() {
        let undefined = BTreeMap::from([("language".into(), "und".into())]);
        let english = BTreeMap::from([("language".into(), "eng".into())]);
        let empty = BTreeMap::new();
        let stream = |expected, actual| {
            verify_tags(
                expected,
                actual,
                "Stream",
                TagScope::Stream,
                OutputProfile::Matroska,
            )
        };
        let container = |expected, actual| {
            verify_tags(
                expected,
                actual,
                "Container",
                TagScope::Container,
                OutputProfile::Matroska,
            )
        };
        assert!(stream(&undefined, &empty).is_ok());
        assert!(container(&undefined, &empty).is_err());
        assert!(stream(&english, &empty).is_err());
        assert!(stream(&undefined, &english).is_err());
        assert!(stream(&empty, &english).is_err());
        let arbitrary = BTreeMap::from([("review_note".into(), "und".into())]);
        assert!(stream(&arbitrary, &empty).is_err());

        let authored = BTreeMap::from([("duration".into(), "Authored duration".into())]);
        let regenerated = BTreeMap::from([("duration".into(), "00:00:00.250000000".into())]);
        assert!(container(&authored, &authored).is_ok());
        for (expected, actual) in [
            (&authored, &empty),
            (&authored, &regenerated),
            (&empty, &authored),
        ] {
            assert_eq!(
                container(expected, actual).unwrap_err().code,
                "VERIFICATION_FAILED"
            );
            assert!(stream(expected, actual).is_ok());
        }
    }

    #[test]
    fn recognizes_only_ffv1_lavc_stream_encoder_tags() {
        use crate::muxing::is_ffv1_lavc_encoder;
        assert!(is_ffv1_lavc_encoder("Lavc ffv1"));
        assert!(is_ffv1_lavc_encoder("Lavc63.24.101 ffv1"));
        assert!(!is_ffv1_lavc_encoder("Lavc63.24.101 libx264"));
        assert!(!is_ffv1_lavc_encoder("Lavc63.24 ffv1"));
        assert!(!is_ffv1_lavc_encoder("MkVx"));
        assert!(!is_ffv1_lavc_encoder(""));
    }
}
