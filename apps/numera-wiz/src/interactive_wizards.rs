//! Interactive terminal wizards implementing FFmWiz (`wizard`) and MuxCls (`mux-clean`) flows.
use anyhow::Result;
use nw_domain::donor_tools::{
    build_composite_filter_graph, estimate_output_bytes, is_safe_output_folder, parse_look_summary,
    parse_quick_mode, parse_volume, sanitize_filename_part, selection_suffix,
    split_ranges_from_points,
};
use std::io::{self, Write};
use std::path::Path;

fn prompt_line(label: &str) -> Result<String> {
    print!("{label}: ");
    io::stdout().flush()?;
    let mut buf = String::new();
    io::stdin().read_line(&mut buf)?;
    // Strip surrounding drag-and-drop quotes cleanly.
    Ok(buf.trim().trim_matches('"').trim_matches('\'').to_owned())
}

pub(crate) fn run_wizard() -> Result<()> {
    println!("=== Numera Wiz Interactive Media Wizard ===");
    println!("1) Quick Output (GIF / Boomerang / Loop / Thumbnail)");
    println!("2) Multi-Input Composite (Overlay / PiP / Side-by-Side / Stack / 2x2 Grid)");
    println!("3) Multi-Part Split & Size Estimator");
    println!("4) Picture Look & Audio Volume Helper");
    println!("5) Stream Cleanup Remux (mux-clean)");
    println!("6) Smart FFmpeg Discovery Status");
    println!("q) Quit");

    let choice = prompt_line("Select mode [1-6 or q]")?;
    match choice.to_ascii_lowercase().as_str() {
        "1" => {
            let spec = prompt_line(
                "Enter quick spec (e.g. gif=12:640, boomerang,loop=2, thumb=3.5, loop=3)",
            )?;
            let plan = parse_quick_mode(&spec)?;
            println!("{}", serde_json::to_string_pretty(&plan)?);
        }
        "2" => {
            let mode = prompt_line("Mode (overlay, pip, hstack, vstack, xstack)")?;
            let corner = prompt_line("Corner for overlay/pip (tl, tr, bl, br, center) [br]")?;
            let scale_s = prompt_line("Scale ratio 0.05..1.0 [0.25]")?;
            let scale: f32 = scale_s.parse().unwrap_or(0.25);
            let opacity_s = prompt_line("Opacity 0.0..1.0 [1.0]")?;
            let opacity: f32 = opacity_s.parse().unwrap_or(1.0);
            let mix = prompt_line("Mix audio tracks? (y/N)")?.eq_ignore_ascii_case("y");
            let graph = build_composite_filter_graph(
                &mode,
                if corner.is_empty() { "br" } else { &corner },
                24,
                scale,
                opacity,
                mix,
            )?;
            println!("filter_complex: {graph}");
        }
        "3" => {
            let dur: f64 = prompt_line("Clip duration in seconds")?.parse()?;
            let pts_raw = prompt_line("Split timestamps in seconds (comma-separated)")?;
            let points: Vec<f64> = pts_raw
                .split(',')
                .filter_map(|s| s.trim().parse::<f64>().ok())
                .collect();
            let vkbps: f64 = prompt_line("Video bitrate kbps [5000]")?
                .parse()
                .unwrap_or(5000.0);
            let akbps: f64 = prompt_line("Audio bitrate kbps [192]")?
                .parse()
                .unwrap_or(192.0);
            let ranges = split_ranges_from_points(dur, &points);
            let est = estimate_output_bytes(dur, vkbps, akbps);
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "part_count": ranges.len(),
                    "ranges": ranges,
                    "estimated_bytes": est,
                }))?
            );
        }
        "4" => {
            let look = prompt_line(
                "Picture look tokens (e.g. 90cw,hflip,gray,denoise=light,sharpen=medium)",
            )?;
            let summary = parse_look_summary(&look)?;
            let vol_raw = prompt_line("Volume (e.g. 1.5, 150%, +6dB) [1.0]")?;
            let factor = if vol_raw.is_empty() {
                1.0
            } else {
                parse_volume(&vol_raw)?
            };
            println!("Look: {summary}\nVolume linear factor: {factor}");
        }
        "5" => return run_mux_clean(None, None),
        "6" => return run_ffmpeg_cli_status(None),
        _ => println!("Wizard exited."),
    }
    Ok(())
}

pub(crate) fn run_mux_clean(input_opt: Option<&Path>, output_opt: Option<&Path>) -> Result<()> {
    println!("=== Numera Wiz Stream Cleanup Remux (Lossless -c copy) ===");
    let input_raw = match input_opt {
        Some(p) => p.to_string_lossy().into_owned(),
        None => prompt_line("Input file or folder path (drag/drop supported)")?,
    };
    let output_raw = match output_opt {
        Some(p) => p.to_string_lossy().into_owned(),
        None => prompt_line("Output folder path")?,
    };
    if !is_safe_output_folder(&input_raw, &output_raw) {
        anyhow::bail!(
            "Unsafe output folder: output cannot be the input folder itself or inside it."
        );
    }
    let audio_mode = prompt_line("Audio rule (all, none, by_language, by_index, by_title) [all]")?;
    let audio_label = if audio_mode.starts_with("by_") {
        prompt_line("Audio selector value (e.g. ja or 0+1)")?
    } else {
        String::new()
    };
    let sub_mode = prompt_line("Subtitle rule (all, none, by_language, by_index, by_title) [all]")?;
    let sub_label = if sub_mode.starts_with("by_") {
        prompt_line("Subtitle selector value (e.g. en)")?
    } else {
        String::new()
    };
    let am = if audio_mode.is_empty() {
        "all"
    } else {
        &audio_mode
    };
    let sm = if sub_mode.is_empty() {
        "all"
    } else {
        &sub_mode
    };
    let suffix = selection_suffix(am, &audio_label, sm, &sub_label);
    let stem = Path::new(&input_raw)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "output".into());
    let clean_stem = sanitize_filename_part(&stem, "output");
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "input": input_raw,
            "output_root": output_raw,
            "folder_safe": true,
            "selection_suffix": suffix,
            "example_output_name": format!("{clean_stem} {suffix}.mkv"),
            "next_step": "Run `Numera-Wiz-cli streams clean` or open Studio Export -> Cleanup to execute with full streamhash verification.",
        }))?
    );
    Ok(())
}

pub(crate) fn run_ffmpeg_cli_status(data_dir: Option<&Path>) -> Result<()> {
    let found = nw_platform::ffmpeg_discovery::discover(None, None, None, data_dir, true);
    match found {
        Some(tools) => {
            let banner =
                nw_platform::ffmpeg_discovery::validate_pair(&tools.ffmpeg, &tools.ffprobe).ok();
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "available": banner.is_some(),
                    "ffmpeg": tools.ffmpeg,
                    "ffprobe": tools.ffprobe,
                    "source": tools.source,
                    "version": banner,
                }))?
            );
        }
        None => {
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "available": false,
                    "message": "FFmpeg was not detected. Configure a custom path in Preferences -> FFmpeg Engine or pass --components-dir.",
                }))?
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mux_clean_rejects_recursive_output_inside_input() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("cleaned");
        assert!(run_mux_clean(Some(dir.path()), Some(dir.path())).is_err());
        assert!(run_mux_clean(Some(dir.path()), Some(&nested)).is_err());
    }

    #[test]
    fn ffmpeg_cli_status_runs_cleanly_without_panic() {
        assert!(run_ffmpeg_cli_status(None).is_ok());
    }
}
