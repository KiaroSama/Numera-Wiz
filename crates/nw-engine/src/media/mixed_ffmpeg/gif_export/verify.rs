use super::*;
use serde::Deserialize;

#[derive(Deserialize)]
struct Probe {
    streams: [Stream; 1],
    frames: Vec<Frame>,
}
#[derive(Deserialize)]
struct Stream {
    codec_name: String,
    width: u16,
    height: u16,
    time_base: String,
}
#[derive(Deserialize)]
struct Frame {
    pts: u64,
    duration: u16,
}

fn verify_loop_extension(bytes: &[u8], loop_mode: Loop) -> Result<()> {
    // The pinned GIF muxer writes the application extension immediately
    // after the logical screen descriptor and its optional global palette.
    const FOREVER: &[u8] = b"\x21\xff\x0bNETSCAPE2.0\x03\x01\x00\x00\x00";
    const FIRST_FRAME_CONTROL: &[u8] = b"\x21\xf9\x04";
    let packed = bytes.get(10).copied().unwrap_or_default();
    let palette_bytes = if packed & 0x80 == 0 {
        0
    } else {
        3 * (1_usize << (usize::from(packed & 7) + 1))
    };
    let content = bytes.get(13 + palette_bytes..).unwrap_or_default();
    let first_frame = match loop_mode {
        Loop::Once => content,
        Loop::Forever => content.strip_prefix(FOREVER).unwrap_or_default(),
    };
    if !first_frame.starts_with(FIRST_FRAME_CONTROL) {
        return Err(invalid(
            "GIF loop extension differs from the reviewed Once or Forever setting",
        ));
    }
    Ok(())
}

pub(super) async fn verify_gif(
    engine: &Engine,
    bytes: &[u8],
    timed: TimedPicture,
    loop_mode: Loop,
    deadline: Instant,
    cancel: &CancellationToken,
) -> Result<()> {
    gif_time_left(deadline)?;
    let token = cancel.clone();
    if !bytes.starts_with(b"GIF89a") || bytes.last() != Some(&b';') {
        return Err(invalid(
            "GIF encoder did not produce a complete GIF89a document",
        ));
    }
    verify_loop_extension(bytes, loop_mode)?;
    let bytes = bytes.to_vec();
    let input = blocking(move || {
        if token.is_cancelled() {
            return Err(DomainError::new(
                "CANCELLED",
                "GIF verification was cancelled",
            ));
        }
        let mut f = tempfile::tempfile().map_err(files::io_error)?;
        f.write_all(&bytes).map_err(files::io_error)?;
        f.rewind().map_err(files::io_error)?;
        Ok(f)
    })
    .await?;
    let mut args = ["-v", "error", "-max_alloc", "67108864", "-threads", "1"]
        .map(str::to_owned)
        .to_vec();
    args.extend(admission::options("gif"));
    args.extend([
        "-ignore_loop".into(),
        "1".into(),
        "-read_intervals".into(),
        format!("%+#{}", timed.frames + 1),
        "-i".into(),
        "fd:".into(),
        "-select_streams".into(),
        "v".into(),
        "-show_entries".into(),
        "stream=codec_name,width,height,time_base:frame=pts,duration".into(),
        "-of".into(),
        "json".into(),
    ]);
    let (ticket, time_left) = engine
        .process_budget
        .acquire_with_time(cancel, || gif_time_left(deadline))
        .await?;
    let result = ticket.finish(
        process::run_readonly(
            Path::new(&engine.ffprobe.path),
            &args,
            time_left,
            24 * 1024,
            input,
            cancel.clone(),
        )
        .await,
    )?;
    let Probe {
        streams: [stream],
        frames,
    } = serde_json::from_slice(&result.stdout)
        .map_err(|_| invalid("GIF stream declaration or decoded frame timing is unavailable"))?;
    if stream.codec_name != "gif"
        || stream.width != timed.width
        || stream.height != timed.height
        || stream.time_base != "1/100"
        || frames.len() as u64 != timed.frames
        || !frames.iter().enumerate().all(|(index, frame)| {
            frame.pts == (index as u64) * u64::from(timed.delay_centiseconds)
                && frame.duration == timed.delay_centiseconds
        })
    {
        return Err(invalid(
            "Decoded GIF raster, cadence or loop playback differs from its reviewed settings",
        ));
    }
    Ok(())
}
