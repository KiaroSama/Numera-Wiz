//! Independent oracles for the exact media and owner fixture inputs.
use super::{Kind, hex};
use anyhow::{Context, Result, ensure};
use nw_domain::{projects::hash, scopes::SignalStatistics};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub(super) struct VerifiedCase<'a> {
    pub subject: &'static str,
    pub variant: &'static str,
    pub fixture: &'static str,
    pub assertions: &'static [&'static str],
    pub input: &'a Value,
    pub observed: &'a Value,
}

fn time(seconds: u32) -> Value {
    json!({"num":seconds.to_string(),"den":"1"})
}

fn span(start: u32, end: u32) -> Value {
    json!({"start":time(start),"end":time(end)})
}

fn scene_generator(input: &Value, colors: &[&str]) -> Result<()> {
    let mut expected = ["-hide_banner", "-nostdin", "-v", "error"]
        .map(str::to_owned)
        .to_vec();
    let mut inputs = String::new();
    for (index, color) in colors.iter().enumerate() {
        expected.extend(["-f", "lavfi", "-i"].map(str::to_owned));
        expected.push(format!("color=c={color}:size=64x48:rate=4:d=1"));
        inputs.push_str(&format!("[{index}:v]"));
    }
    expected.push("-filter_complex".into());
    expected.push(format!("{inputs}concat=n={}:v=1:a=0", colors.len()));
    expected.extend(["-c:v", "ffv1"].map(str::to_owned));
    ensure!(
        input["generator_args"] == json!(expected)
            && input["stream_index"] == 0
            && input["threshold_milli_percent"] == 10_000,
        "Scene fixture arguments, original stream or threshold differ"
    );
    Ok(())
}

fn scene_timestamps(data: &Value, expected: &[u32], scores: std::ops::Range<u64>) -> Result<()> {
    let events = data
        .as_array()
        .context("Scene fixture must retain actual candidates")?;
    ensure!(
        events.len() == expected.len(),
        "Unexpected scene candidate count"
    );
    for (event, at) in events.iter().zip(expected) {
        let source_tick = (u64::from(*at) * 1000).to_string();
        ensure!(
            event["timestamp"] == time(*at)
                && event["source_tick"].as_str() == Some(source_tick.as_str())
                && event["score_milli_percent"]
                    .as_u64()
                    .is_some_and(|score| scores.contains(&score)),
            "Observed scene source tick or score differs"
        );
    }
    Ok(())
}

fn scene_scan(case: &Value, engine: &str) -> Result<()> {
    let (input, observed) = (&case["input"], &case["observed"]);
    scene_generator(input, &["black", "white"])?;
    ensure!(
        input["full_end_seconds"] == 2
            && input["prefix_end_seconds"] == 1
            && observed["frames"] == 8
            && observed["prefix_frames"] == 4
            && observed["prefix_candidates"] == json!([])
            && observed["time_base"] == json!({"num":"1","den":"1000"})
            && hex(input, "source_sha256", 64)? == hex(observed, "source_sha256", 64)?
            && hex(observed, "ffmpeg_sha256", 64)? == engine,
        "Engine scene fixture did not preserve the inspected source clock and tool"
    );
    scene_timestamps(&observed["candidates"], &[1], 80_000..90_000)
}

fn scene_edits(case: &Value, engine: &str) -> Result<()> {
    let (input, observed) = (&case["input"], &case["observed"]);
    let source = &observed["report"];
    scene_generator(input, &["black", "white", "black"])?;
    ensure!(
        input["range"] == span(0, 3)
            && input["program_start"] == time(5)
            && source["scanned_frames"] == 12
            && source["time_base"] == json!({"num":"1","den":"1000"})
            && hex(input, "source_sha256", 64)? == hex(source, "source_sha256", 64)?
            && hex(source, "ffmpeg_sha256", 64)? == engine,
        "Owner scene receipt does not identify the exercised source and program clocks"
    );
    scene_timestamps(&source["candidates"], &[1, 2], 10_000..100_001)?;
    let positions = json!([time(6), time(7)]);
    for action in ["marker_positions", "subclip_positions", "cut_positions"] {
        ensure!(
            observed[action] == positions,
            "Scene edit mapped to different timeline positions"
        );
    }
    ensure!(
        observed["marker_count"] == 2
            && observed["subclip_count"] == 3
            && observed["split_count"] == 2
            && observed["placed_source_matches"] == true
            && observed["child_source_ranges"] == json!([span(1, 2), span(1, 2), span(2, 3)])
            && observed["restored_source_range"] == span(0, 3)
            && observed["bad_tick_code"] == "INVALID_SCENE_SELECTION"
            && observed.get("bad_tick_receipt").is_some_and(Value::is_null),
        "Owner scene mutation observations or negative receipt differ"
    );
    Ok(())
}

fn asset_log(case: &Value, source: &str) -> Result<()> {
    let (input, observed) = (&case["input"], &case["observed"]);
    let expected = json!({
        "description":"Black then white", "tape":"Reel 01", "scene":"3", "take":"1",
        "comment":"\u{0646}\u{0645}\u{0648}\u{0646}\u{0647}",
    });
    let empty = json!({"description":"","tape":"","scene":"","take":"","comment":""});
    ensure!(
        input["fields"] == expected
            && observed["loaded_fields"] == expected
            && observed["cleared_fields"] == empty
            && observed["save_revision"] == "8"
            && observed["undo_revision"] == "9"
            && hex(input, "source_sha256", 64)? == source
            && hex(observed, "source_after_sha256", 64)? == source,
        "Asset log did not round-trip exact UTF-8 fields, undo, and unchanged media bytes"
    );
    Ok(())
}

fn monitor_identity() -> String {
    let mut rgba = Vec::with_capacity(160 * 90 * 4);
    for _ in 0..90 {
        for (columns, pixel) in [
            (53, [0, 0, 0, 255]),
            (53, [255, 255, 255, 255]),
            (54, [255, 0, 0, 255]),
        ] {
            for _ in 0..columns {
                rgba.extend(pixel);
            }
        }
    }
    hash(&rgba)
}

fn pixel(value: &Value) -> Result<u64> {
    value
        .as_u64()
        .filter(|value| *value <= 255)
        .context("Missing recorded 8-bit scope sample")
}

fn peaks(samples: &Value, count: usize, minimum: u64) -> Result<()> {
    let values = samples["peaks"]
        .as_array()
        .context("Missing recorded scope peaks")?;
    ensure!(values.len() == count, "Unexpected scope peak count");
    for value in values {
        ensure!(
            pixel(value)? > minimum,
            "A required scope signal peak was absent"
        );
    }
    ensure!(
        pixel(&samples["empty"])? < 48,
        "Unexpected data in empty scope area"
    );
    Ok(())
}

pub(super) fn verify_signal(case: &Value) -> Result<()> {
    let (input, observed) = (&case["input"], &case["observed"]);
    ensure!(
        input["width"] == 160
            && input["height"] == 90
            && input["band_widths"] == json!([53, 53, 54])
            && hex(input, "monitor_rgba_sha256", 64)? == monitor_identity(),
        "Scopes did not examine the exact three-band RGBA monitor fixture"
    );
    let levels: SignalStatistics = serde_json::from_value(observed["statistics"].clone())?;
    levels.validate()?;
    for (level, lo, mean, hi) in [
        (levels.y, 16, 104.40625, 235),
        (levels.cb, 102, 119.225, 128),
        (levels.cr, 128, 165.8, 240),
    ] {
        ensure!(
            level.min.abs_diff(lo) <= 1
                && level.max.abs_diff(hi) <= 1
                && level.p10 == level.min
                && level.p90 == level.max
                && (level.mean - mean).abs() <= 1.0,
            "Measured signal code distribution differs"
        );
    }
    let rasters = observed["rasters"]
        .as_array()
        .context("Missing actual scope rasters")?;
    ensure!(
        rasters.len() == 4,
        "Expected four directly measured scope rasters"
    );
    let mut graphs = BTreeSet::from([hex(observed, "statistics_graph_sha256", 64)?]);
    for (raster, (kind, width, height)) in rasters.iter().zip([
        ("luma_histogram", 256, 128),
        ("luma_waveform", 160, 256),
        ("rgb_parade", 240, 128),
        ("chroma_vectorscope", 192, 192),
    ]) {
        ensure!(
            raster["kind"] == kind
                && raster["width"] == width
                && raster["height"] == height
                && graphs.insert(hex(raster, "graph_sha256", 64)?),
            "Scope presentation kind, dimensions or graph identity differs"
        );
        hex(raster, "rgba_sha256", 64)?;
    }
    peaks(&rasters[0]["pixels"], 3, 100)?;
    peaks(&rasters[3]["pixels"], 2, 48)?;
    let waveform = rasters[1]["pixels"]
        .as_array()
        .context("Missing waveform bands")?;
    ensure!(waveform.len() == 3, "Incomplete waveform scope fixture");
    for band in waveform {
        ensure!(
            pixel(&band["peak"])? > 100 && pixel(&band["empty"])? < 48,
            "Unexpected waveform band position"
        );
    }
    let parade = rasters[2]["pixels"]
        .as_array()
        .context("Missing individual RGB parade channels")?;
    ensure!(parade.len() == 3, "Incomplete RGB parade channels");
    for channel in parade {
        let values = channel.as_array().context("Missing parade samples")?;
        ensure!(values.len() == 5, "Incomplete parade sample points");
        for (index, sample) in values.iter().enumerate() {
            let code = pixel(sample)?;
            ensure!(
                if index < 3 { code > 80 } else { code < 24 },
                "RGB parade sample differs from expected active and empty rows"
            );
        }
    }
    Ok(())
}

fn observed_case<'a>(
    case: &'a Value,
    subject: &'static str,
    variant: &'static str,
    fixture: &'static str,
    assertions: &'static [&'static str],
) -> VerifiedCase<'a> {
    VerifiedCase {
        subject,
        variant,
        fixture,
        assertions,
        input: &case["input"],
        observed: &case["observed"],
    }
}

pub(super) fn verify(receipt: &Value, kind: Kind) -> Result<[VerifiedCase<'_>; 2]> {
    let cases = &receipt["cases"];
    ensure!(
        cases.as_object().is_some_and(|cases| cases.len() == 2),
        "Unexpected suite cases in hosted fixture receipt"
    );
    let engine = hex(receipt, "ffmpeg_sha256", 64)?;
    match kind {
        Kind::Media => {
            scene_scan(&cases["scene-scan"], engine)?;
            verify_signal(&cases["signal-scopes"])?;
            Ok([
                observed_case(
                    &cases["scene-scan"],
                    "CD27",
                    "analysis.scenes.plan/source-pts",
                    "ffv1-black-white-four-fps",
                    &[
                        "The detected change occurred at original source tick 1000",
                        "The half-open prefix ended before the change and returned no candidates",
                    ],
                ),
                observed_case(
                    &cases["signal-scopes"],
                    "CD28",
                    "analysis.scopes.request/decoded-pixels",
                    "three-band-rgba-monitor",
                    &[
                        "BT.709 code extrema, percentiles and means matched the three input bands",
                        "Four distinct graph and raster receipts matched independent scope pixel witnesses",
                    ],
                ),
            ])
        }
        Kind::Owner => {
            scene_edits(&cases["scene-edits"], engine)?;
            asset_log(
                &cases["asset-log"],
                hex(&cases["scene-edits"]["input"], "source_sha256", 64)?,
            )?;
            Ok([
                observed_case(
                    &cases["scene-edits"],
                    "CD27",
                    "analysis.scenes.plan/owner-edits",
                    "ffv1-black-white-black-program-offset",
                    &[
                        "Original scene ticks mapped to program times 6 and 7 for markers, subclips and cuts",
                        "Subclip placement and undo preserved the independently read original source ranges",
                        "Invalid scene tick was rejected without an accepted receipt",
                    ],
                ),
                observed_case(
                    &cases["asset-log"],
                    "CD18",
                    "assets.metadata.update/project-log",
                    "utf8-asset-log-undo",
                    &[
                        "Project logging fields round-tripped including multibyte UTF-8",
                        "Undo restored empty logging fields and the original source bytes remained identical",
                    ],
                ),
            ])
        }
    }
}
