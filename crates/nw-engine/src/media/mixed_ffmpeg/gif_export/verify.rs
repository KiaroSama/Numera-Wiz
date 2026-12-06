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
    timed
        .verify_encoded(bytes, loop_mode)
        .map_err(|error| DomainError::new("INVALID_PLAN", error.message))?;
    gif_time_left(deadline)?;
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
