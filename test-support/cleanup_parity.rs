//! Compare the same retain-all copy across the existing hosted journeys.
use super::fixture;
use nw_domain::mux::{CleanAction, CleanResolution, Preservation, StreamKind};
use std::path::Path;
use tokio_util::sync::CancellationToken;

const LINUX_X64_SHA256: &str = "56f0c22f9f53ae47a2b3c90713ec545885e959e5efd45469aad4195d3e1d4326";
const LINUX_X64_BYTES: &str = "197895";
const OUTPUT_FLAGS: &[&str] = &[
    "-fflags",
    "+bitexact",
    "-flags:v",
    "+bitexact",
    "-threads:v",
    "1",
];

pub async fn generate() -> fixture::Media {
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        let media = fixture::generate_with_output_flags(OUTPUT_FLAGS).await;
        let source =
            nw_platform::files::identity(&media.source, &CancellationToken::new()).unwrap();
        assert_eq!(
            source.sha256, LINUX_X64_SHA256,
            "Shared Linux x64 cleanup fixture"
        );
        assert_eq!(source.bytes, LINUX_X64_BYTES);
        media
    } else {
        fixture::generate().await
    }
}

pub fn assert_copy(
    media: &fixture::Media,
    resolution: &CleanResolution,
    source_sha256: &str,
    output: &Path,
    output_sha256: &str,
    output_bytes: &str,
) {
    assert_eq!(resolution.action, CleanAction::CopyUnchanged);
    assert_eq!(resolution.preservation, Preservation::default());
    assert!(resolution.reasons.is_empty());
    assert_eq!(resolution.warnings, ["NO_SUBTITLE_MATCH"]);
    assert!(resolution.metadata_patch.is_none() && resolution.chapter_import.is_none());
    assert_eq!(resolution.streams.len(), 3);
    assert_eq!(resolution.outcomes.len(), 3);
    for (index, kind) in [StreamKind::Video, StreamKind::Audio, StreamKind::Audio]
        .into_iter()
        .enumerate()
    {
        let stream = &resolution.streams[index];
        let outcome = &resolution.outcomes[index];
        assert_eq!(stream.index, index as u32);
        assert_eq!(stream.kind, kind);
        assert_eq!(outcome.source_index, stream.index);
        assert_eq!(outcome.output_index, Some(stream.index));
        assert_eq!(outcome.reason, "Retained by resolved policy");
    }
    let source = nw_platform::files::identity(&media.source, &CancellationToken::new()).unwrap();
    assert_eq!(source_sha256, source.sha256);
    assert_eq!(output_sha256, source.sha256);
    assert_eq!(output_bytes, source.bytes);
    assert!(
        std::fs::read(output).unwrap() == std::fs::read(&media.source).unwrap(),
        "Published retain-all bytes must match the authenticated source"
    );
}
