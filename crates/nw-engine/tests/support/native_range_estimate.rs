use crate::fixture::Media;
use nw_domain::video_signaling::{
    Range,
    estimate::{Coverage, Hint, Input, MAX_SAMPLES, STRIDES},
};
use nw_engine::Engine;
use nw_platform::{files::SourceStamp, process};
use serde_json::{Value, json};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy)]
enum ColorSeries {
    Limited,
    Full,
    Mix,
}

impl ColorSeries {
    fn name(self) -> &'static str {
        match self {
            Self::Limited => "limited",
            Self::Full => "full",
            Self::Mix => "mixed",
        }
    }

    fn wide(self, frame: u32) -> bool {
        matches!(self, Self::Full) || matches!(self, Self::Mix) && frame >= 120
    }
}

async fn original(
    engine: &Engine,
    media: &Media,
    name: &str,
    series: ColorSeries,
    frames: u32,
    cancel: &CancellationToken,
) -> nw_domain::records::Asset {
    let source = media.directory.path().join(format!("{name}.yuv"));
    let output = media.directory.path().join(format!("{name}.mkv"));
    let mut raw = Vec::new();
    for index in 0..frames {
        let [y0, y1, cb0, cb1] = if series.wide(index) {
            [0, 255, 12, 246]
        } else {
            [16, 235, 16, 240]
        };
        raw.extend([y0; 128]);
        raw.extend([y1; 128]);
        raw.extend([cb0; 32]);
        raw.extend([cb1; 32]);
        raw.extend([128; 64]);
    }
    std::fs::write(&source, raw).unwrap();
    let bin = media.bin.join("ffmpeg");
    process::run(
        &bin,
        &[
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-f",
            "rawvideo",
            "-pixel_format",
            "yuv420p",
            "-video_size",
            "16x16",
            "-framerate",
            "20",
            "-i",
            source.to_str().unwrap(),
            "-vf",
            "setparams=range=limited",
            "-c:v",
            "ffv1",
            "-threads",
            "1",
            "-pix_fmt",
            "yuv420p",
            output.to_str().unwrap(),
        ]
        .map(str::to_owned),
        Duration::from_secs(30),
        4096,
        cancel.clone(),
    )
    .await
    .unwrap();
    engine
        .register(output, "fixture".into(), cancel.clone())
        .await
        .unwrap()
}

async fn measure(
    engine: &Engine,
    asset: &nw_domain::records::Asset,
    stride: u16,
    cancel: &CancellationToken,
) -> nw_domain::video_signaling::estimate::Report {
    let source = SourceStamp::capture_resolved(std::path::Path::new(&asset.identity.path)).unwrap();
    engine
        .estimate_source_range(
            asset,
            source,
            &Input {
                asset_id: asset.id.clone(),
                stream_index: 0,
                stride,
            },
            cancel.clone(),
        )
        .await
        .unwrap()
}

pub(crate) async fn exercise(engine: &Engine, media: &Media, cancel: &CancellationToken) -> Value {
    let mut evidence = Vec::new();
    for series in [ColorSeries::Limited, ColorSeries::Full, ColorSeries::Mix] {
        let source = original(engine, media, series.name(), series, 241, cancel).await;
        for stride in STRIDES {
            let report = measure(engine, &source, stride, cancel).await;
            assert_eq!(report.coverage, Coverage::CompleteAtStride);
            assert_eq!(report.declared_range, Some(Range::Limited));
            assert_eq!(report.native_bit_depth, 8);
            let ordinals = (0_u32..241)
                .step_by(usize::from(stride))
                .collect::<Vec<_>>();
            assert_eq!(
                report
                    .samples
                    .iter()
                    .map(|sample| sample.decoded_frame_index)
                    .collect::<Vec<_>>(),
                ordinals
            );
            for sample in &report.samples {
                let [y0, y1, cb0, cb1] = if series.wide(sample.decoded_frame_index) {
                    [0, 255, 12, 246]
                } else {
                    [16, 235, 16, 240]
                };
                assert_eq!(
                    (
                        sample.codes.y.min,
                        sample.codes.y.max,
                        sample.codes.cb.min,
                        sample.codes.cb.max,
                        sample.codes.cr.min,
                        sample.codes.cr.max
                    ),
                    (y0, y1, cb0, cb1, 128, 128),
                );
            }
            let full = ordinals.iter().filter(|index| series.wide(**index)).count();
            assert_eq!(report.summary.possible_full_range_frames, full);
            assert_eq!(
                report.summary.limited_compatible_frames,
                ordinals.len() - full
            );
            assert_eq!(report.summary.indeterminate_frames, 0);
            let expected_hint = if matches!(series, ColorSeries::Limited) {
                Hint::LimitedCompatible
            } else {
                Hint::PossibleFullRange
            };
            assert_eq!(report.summary.hint, expected_hint);
            evidence.push(json!({"source":series.name(),"stride":stride,"sample_count":ordinals.len(),"possible_full_samples":full}));
        }
    }
    let long = original(
        engine,
        media,
        "range-cap",
        ColorSeries::Limited,
        651,
        cancel,
    )
    .await;
    let report = measure(engine, &long, 5, cancel).await;
    assert_eq!(report.coverage, Coverage::SampleLimitReached);
    assert_eq!(report.samples.len(), MAX_SAMPLES);
    assert_eq!(report.samples.last().unwrap().decoded_frame_index, 635);
    json!({"native_samples_exact": true,"cases":evidence,"sample_limit_coverage": report.coverage, "sample_limit":MAX_SAMPLES})
}
