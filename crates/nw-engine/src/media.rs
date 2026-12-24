//! Observe actual identified components through the shared supervised process budget.
mod affine_picture;
mod audio_tracks;
mod browser_preview;
mod configured_audio;
mod contact_sheet;
mod cover_extract;
mod crop_matte;
mod dip_to_black;
#[cfg(test)]
mod engine_gap_coverage_tests;
pub(super) mod execution;
pub(super) mod mixed_ffmpeg;
pub(super) mod normalized_pair;
mod picture_effects;
pub(super) mod preview;
mod preview_audio;
#[cfg(test)]
mod preview_coverage_tests;
#[cfg(test)]
mod retained_preview_coverage_tests;
mod retained_program;
mod scene_analysis;
mod signal_scopes;
mod signal_statistics;
pub use signal_scopes::RenderedScope;
pub use signal_statistics::MeasuredSignal;
mod stream_observations;
pub(super) mod verification;
mod video_cadence;
mod video_range;
mod volume;
use super::{Engine, blocking};
pub use browser_preview::{BrowserMp4Part, BrowserSegment, browser_mp4_stream};
use nw_domain::{
    DomainError, Result,
    media::{ComponentIdentity, ENCODERS, FILTERS, MUXERS, MediaTools},
};
use nw_platform::{files, process};
use std::{collections::BTreeSet, path::Path, time::Duration};
use tokio_util::sync::CancellationToken;

pub(super) async fn qualify(engine: &Engine, cancel: CancellationToken) -> Result<MediaTools> {
    let phase = cancel.child_token();
    let work = observe(engine, phase.clone());
    tokio::pin!(work);
    tokio::select! {
        result = &mut work => result,
        _ = tokio::time::sleep(Duration::from_secs(15)) => {
            phase.cancel();
            // Drive the same supervisor to confirmed reap; dropping it would quarantine capacity.
            let result = work.await;
            if let Err(error) = result
                && matches!(error.code.as_str(), "TREE_TERMINATION_UNCERTAIN" | "PROCESS_WAIT_FAILED" | "PROCESS_CAPTURE_FAILED" | "PROCESS_LAUNCH_FAILED")
            {
                return Err(error);
            }
            Err(DomainError::new("PROCESS_TIMEOUT", "Media qualification exceeded its15-second total deadline"))
        }
    }
}
pub(super) async fn identities(engine: &Engine, cancel: CancellationToken) -> Result<()> {
    let ffmpeg = engine.ffmpeg.clone();
    let ffprobe = engine.ffprobe.clone();
    blocking(move || revalidate_identities([&ffmpeg, &ffprobe], &cancel)).await
}
pub(super) fn revalidate_identities(
    identities: [&nw_domain::records::FileIdentity; 2],
    cancel: &CancellationToken,
) -> Result<()> {
    for identity in identities {
        files::revalidate(identity, cancel).map_err(|error| {
            if error.code == "CANCELLED" {
                error
            } else {
                DomainError::new(
                    "COMPONENT_CHANGED",
                    "Media executable differs from the Engine's frozen identity",
                )
            }
        })?;
    }
    Ok(())
}
async fn observe(engine: &Engine, cancel: CancellationToken) -> Result<MediaTools> {
    identities(engine, cancel.clone()).await?;
    for (flag, required, kind) in [
        ("-filters", FILTERS, Listing::Filters),
        ("-encoders", ENCODERS, Listing::Codecs),
        ("-muxers", MUXERS, Listing::Muxers),
    ] {
        let names = listing(engine, flag, kind, cancel.clone()).await?;
        if required.iter().any(|name| !names.contains(*name)) {
            return Err(DomainError::new(
                "COMPONENT_UNAVAILABLE",
                format!("Identified FFmpeg lacks the exact required {flag} component names"),
            ));
        }
    }
    identities(engine, cancel.clone()).await?;
    if cancel.is_cancelled() {
        return Err(DomainError::new(
            "CANCELLED",
            "Media qualification cancelled",
        ));
    }
    let tools = MediaTools {
        ffmpeg: ComponentIdentity {
            sha256: engine.ffmpeg.sha256.clone(),
            bytes: engine.ffmpeg.bytes.clone(),
        },
        ffprobe: ComponentIdentity {
            sha256: engine.ffprobe.sha256.clone(),
            bytes: engine.ffprobe.bytes.clone(),
        },
        filters: FILTERS.iter().map(|name| (*name).into()).collect(),
        encoders: ENCODERS.iter().map(|name| (*name).into()).collect(),
        muxers: MUXERS.iter().map(|name| (*name).into()).collect(),
    };
    tools.validate()?;
    Ok(tools)
}
pub(super) async fn listing(
    engine: &Engine,
    flag: &str,
    kind: Listing,
    cancel: CancellationToken,
) -> Result<BTreeSet<String>> {
    listing_with_time(engine, flag, kind, cancel, None).await
}

async fn listing_with_time(
    engine: &Engine,
    flag: &str,
    kind: Listing,
    cancel: CancellationToken,
    remaining: Option<&(dyn Fn() -> Result<Duration> + Sync)>,
) -> Result<BTreeSet<String>> {
    let args = ["-hide_banner", flag].map(String::from);
    let maximum = Duration::from_secs(5);
    let (ticket, deadline) = if let Some(remaining) = remaining {
        engine
            .process_budget
            .acquire_with_time(&cancel, remaining)
            .await?
    } else {
        (engine.process_budget.acquire(&cancel).await?, maximum)
    };
    let result = process::run_with_output_limits(
        Path::new(&engine.ffmpeg.path),
        &args,
        deadline.min(maximum),
        256 * 1024,
        4096,
        cancel,
    )
    .await;
    let result = ticket.finish(result)?;
    let stdout = std::str::from_utf8(&result.stdout).map_err(|_| {
        DomainError::new(
            "COMPONENT_UNAVAILABLE",
            "Media component listing must be bounded UTF-8",
        )
    })?;
    Ok(names(stdout, kind).into_iter().map(String::from).collect())
}

#[derive(Clone, Copy)]
pub(super) enum Listing {
    Filters,
    Codecs,
    Demuxers,
    Muxers,
    PixelFormats,
    SampleFormats,
    AcceleratorMethods,
}
fn names(text: &str, kind: Listing) -> BTreeSet<&str> {
    text.lines()
        .filter_map(|line| {
            if matches!(kind, Listing::Demuxers | Listing::Muxers)
                && line.as_bytes().get(3) == Some(&b'd')
            {
                return None;
            }
            let mut columns = line.split_whitespace();
            let flags = columns.next()?;
            if matches!(kind, Listing::AcceleratorMethods) {
                return columns.next().is_none().then_some(flags);
            }
            let name = columns.next()?;
            if matches!(kind, Listing::SampleFormats) {
                let depth = name.parse::<u8>().ok()?;
                return (1..=64).contains(&depth).then_some(flags);
            }
            // Compact FFmpeg builds omit the descriptive text for codecs and formats.
            // Only the table fields needed to recognize each row are mandatory.
            let admitted = match kind {
                Listing::Filters => {
                    let pads = columns.next()?;
                    // FFmpeg9 emits two flags; retain the older three-flag format too.
                    matches!(flags.len(), 2 | 3)
                        && flags.bytes().all(|b| b".TSC".contains(&b))
                        && pads.contains("->")
                        && pads.bytes().all(|b| b"AVN|->".contains(&b))
                }
                Listing::Codecs => {
                    flags.len() == 6
                        && matches!(flags.as_bytes()[0], b'V' | b'A' | b'S')
                        && flags
                            .bytes()
                            .skip(1)
                            .all(|b| b == b'.' || b.is_ascii_uppercase())
                }
                Listing::Demuxers => matches!(flags, "D" | "DE"),
                Listing::Muxers => matches!(flags, "E" | "DE"),
                Listing::PixelFormats => {
                    flags.len() == 5
                        && flags.bytes().all(|byte| b".IOHPB".contains(&byte))
                        && columns
                            .next()
                            .is_some_and(|count| count.parse::<u8>().is_ok())
                }
                Listing::SampleFormats | Listing::AcceleratorMethods => false,
            };
            admitted.then_some(name)
        })
        .flat_map(|name| name.split(','))
        .filter(|name| {
            !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        })
        .collect()
}

#[cfg(test)]
pub(super) fn assert_listing_admission() {
    // Two flag columns follow the pinned FFmpeg9 show_filters output, including
    // sources and dynamic input counts. Header/description text is never a name.
    let filters = names(
        "Filters:\n  T.. = Timeline support\n  .S. = Slice threading\n  ------\n .. color             |->V       Provide an opaque color input.\n TS trim              V->V       Pick a finite range.\n .. concat            N->N       Concatenate inputs.\n ... setpts           V->V       Legacy three-flag listing.\n .. made_up           invalid    color trim asetpts\n color appears only in prose\n",
        Listing::Filters,
    );
    assert_eq!(
        filters,
        BTreeSet::from(["color", "trim", "concat", "setpts"])
    );
    assert!(!filters.contains("asetpts"));
    let encoders = names(
        "Encoders:\n V..... = Video\n VF.... ffv1                 \n V..... rawvideo             \n A....D pcm_s16le            PCM signed 16-bit little-endian\n ...... invented             ffv1\n",
        Listing::Codecs,
    );
    assert_eq!(encoders, BTreeSet::from(["ffv1", "pcm_s16le", "rawvideo"]));
    let muxers = names(
        "Muxers:\n .E. = Muxing supported\n  E  matroska        \n  E  rawvideo        \n D   input_only      Matroska\n",
        Listing::Muxers,
    );
    assert_eq!(muxers, BTreeSet::from(["matroska", "rawvideo"]));
    let demuxers = names(
        "Formats:\n D.. = Demuxing supported\n D   matroska,webm    \n D d lavfi            Libavfilter virtual input",
        Listing::Demuxers,
    );
    assert_eq!(demuxers, BTreeSet::from(["matroska", "webm"]));
    let pix = names(
        "IO... yuv420p 3 12 8-8-8\nI.... = header",
        Listing::PixelFormats,
    );
    assert_eq!(pix, BTreeSet::from(["yuv420p"]));
    let samples = names("name depth\ns16 16\nfltp 32\n", Listing::SampleFormats);
    assert_eq!(samples, BTreeSet::from(["fltp", "s16"]));
    let devices = names(
        "Hardware acceleration methods:\ncuda\n\n",
        Listing::AcceleratorMethods,
    );
    assert_eq!(devices, BTreeSet::from(["cuda"]));
    verification::exercise();
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
        .block_on(exercise_preview_filter_deadline());
}

#[cfg(test)]
async fn exercise_preview_filter_deadline() {
    use nw_domain::records::FileIdentity;

    let unused = FileIdentity {
        path: "filter listing must not launch".into(),
        bytes: "0".into(),
        sha256: String::new(),
    };
    let engine = Engine {
        ffmpeg: unused.clone(),
        ffprobe: unused,
        process_budget: Default::default(),
        component_capabilities: Default::default(),
        gpu: Default::default(),
    };
    let cancel = CancellationToken::new();
    let first = engine.process_budget.acquire(&cancel).await.unwrap();
    let second = engine.process_budget.acquire(&cancel).await.unwrap();
    engine
        .require_composition_filters(
            BTreeSet::new(),
            false,
            cancel.clone(),
            Some(&|| panic!("Filter-free previews must skip process admission and listing")),
        )
        .await
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_millis(5);
    let remaining = || {
        deadline
            .checked_duration_since(std::time::Instant::now())
            .ok_or_else(|| DomainError::new("PROCESS_TIMEOUT", "Preview filter deadline expired"))
    };
    assert_eq!(
        engine
            .require_composition_filters(BTreeSet::new(), true, cancel, Some(&remaining))
            .await
            .unwrap_err()
            .code,
        "PROCESS_TIMEOUT"
    );
    first.finish(Ok(())).unwrap();
    second.finish(Ok(())).unwrap();
    assert_eq!(engine.process_budget.status(), (2, 2, 0));
}
