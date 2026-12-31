//! Schedule verified Program pixels and audio only while their owner keeps the display lease live.
use super::*;
use crate::client::preview_delivery::ProgramMonitorConnection;
use nw_domain::{
    commands,
    download::{SaveControl, SaveSession},
    preview::{
        ProgramSegmentInput,
        program_delivery::{PROGRAM_AUDIO_RATE, program_audio_boundary},
    },
};
use nw_engine::{Engine, NativePreviewPipe, NativePreviewProfile};
use nw_platform::download::VerifiedProgramInput;
use std::time::Instant;
use tokio::sync::oneshot;

impl NativeClient {
    pub(crate) async fn play_retained_program(
        &self,
        capture: Request,
        frame_rate: Rational,
        audio: bool,
        mailbox: &NativePictureMailbox,
        ctx: &nw_gpu::RepaintContext,
    ) -> Result<()> {
        let selection: ProgramSegmentInput = commands::parse(capture.params.clone())?;
        selection
            .resolution
            .validate_program_preview(selection.range, frame_rate)?;
        let (width, height) = selection.resolution.dimensions();
        let profile = NativePreviewProfile {
            generation: mailbox.generation(),
            range: selection.range,
            frame_rate,
            width,
            height,
            audio,
        };
        let control = Arc::new(SaveControl::default());
        let _session = SaveSession(control.clone());
        let staged = self.stage_monitor_program(&capture, &control);
        tokio::pin!(staged);
        let (copy, lease) = tokio::select! {
            biased;
            _ = cancelled(mailbox) => {
                control.cancel();
                if let Ok((_, lease)) = staged.await {
                    lease.close().await;
                }
                return Ok(());
            }
            result = &mut staged => result?,
        };
        let result = async {
            refresh_display(&lease, mailbox, ctx).await?;
            let stop = CancellationToken::new();
            let work = async {
                let writer_cancel = control.clone();
                let input =
                    tokio::task::spawn_blocking(move || copy.finish_playback(&writer_cancel))
                        .await??;
                let engine = self.program_decoder().await?;
                present(&engine, input, profile, mailbox, ctx, &stop).await
            };
            let watch = refresh_while_visible(&lease, mailbox, ctx);
            tokio::pin!(work, watch);
            let halted = tokio::select! {
                biased;
                _ = cancelled(mailbox) => Ok(()),
                result = &mut watch => result,
                result = &mut work => return result,
            };
            mailbox.set_display_deadline(Instant::now());
            ctx.request_repaint();
            control.cancel();
            stop.cancel();
            let _settled = work.await;
            halted
        }
        .await;
        mailbox.set_display_deadline(Instant::now());
        ctx.request_repaint();
        lease.close().await;
        result
    }

    async fn program_decoder(&self) -> Result<Engine> {
        let components = match self.components.clone() {
            Some(explicit) => explicit,
            #[cfg(feature = "embedded-media")]
            None => {
                let root = self.root.clone();
                tokio::task::spawn_blocking(move || crate::portable_media::installed(&root))
                    .await??
            }
            #[cfg(not(feature = "embedded-media"))]
            None => anyhow::bail!(
                "Select local FFmpeg and FFprobe with --components-dir to play the Program preview"
            ),
        };
        let ffmpeg = if cfg!(windows) {
            "ffmpeg.exe"
        } else {
            "ffmpeg"
        };
        let ffprobe = if cfg!(windows) {
            "ffprobe.exe"
        } else {
            "ffprobe"
        };
        Ok(Engine::new(components.join(ffmpeg), components.join(ffprobe)).await?)
    }
}

async fn refresh_while_visible(
    lease: &ProgramMonitorConnection,
    mailbox: &NativePictureMailbox,
    ctx: &nw_gpu::RepaintContext,
) -> Result<()> {
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        refresh_display(lease, mailbox, ctx).await?;
    }
}

async fn refresh_display(
    lease: &ProgramMonitorConnection,
    mailbox: &NativePictureMailbox,
    ctx: &nw_gpu::RepaintContext,
) -> Result<()> {
    let expires = lease.refresh().await?;
    mailbox.set_display_deadline(expires);
    ctx.request_repaint_after(expires.saturating_duration_since(Instant::now()));
    Ok(())
}

async fn present(
    engine: &Engine,
    input: VerifiedProgramInput,
    profile: NativePreviewProfile,
    mailbox: &NativePictureMailbox,
    ctx: &nw_gpu::RepaintContext,
    cancel: &CancellationToken,
) -> Result<()> {
    let sample_frames = if profile.audio {
        program_audio_boundary(profile.range)?.sample_frames
    } else {
        0
    };
    let (mut pipe, sink) = NativePreviewPipe::start_retained(profile, cancel)?;
    let decode_cancel = pipe.cancellation();
    let mut device = if profile.audio {
        Some(AudioPlayout::open_retained(sample_frames, decode_cancel.clone()).await?)
    } else {
        None
    };
    let control = pipe.control();
    let [mut video, mut audio] = pipe.take_receivers();
    let (sender, mut picture_clock) = watch::channel(profile.range.start);
    let mut audio_progress = sender.subscribe();
    let done = CancellationToken::new();
    let (started, origin) = oneshot::channel();
    let (feed, sound_clock) = device.as_mut().map_or((None, None), |device| {
        (Some(&mut device.feed), Some(&mut device.clock))
    });
    let render = async {
        let mut started = Some(started);
        while let Some(frame) = video.recv().await {
            if let Some(started) = started.take() {
                let _accepted = started.send(tokio::time::Instant::now());
            }
            wait_for_time(&mut picture_clock, frame.pts, &decode_cancel).await?;
            if decode_cancel.is_cancelled() {
                return Ok::<_, anyhow::Error>(());
            }
            ensure!(
                frame.generation == mailbox.generation() && mailbox.display_allowed(),
                "Program playback generation or authority changed"
            );
            mailbox.publish(NativePictureFrame {
                width: profile.width as usize,
                height: profile.height as usize,
                at: frame.pts,
                rgba: frame.bytes,
            });
            ctx.request_repaint();
        }
        if started.is_some() && !decode_cancel.is_cancelled() {
            anyhow::bail!("Program playback produced no picture");
        }
        wait_for_time(&mut picture_clock, profile.range.end, &decode_cancel).await
    };
    let sound = async {
        if let Some(feed) = feed {
            while let Some(packet) = audio.recv().await {
                tokio::select! {
                    biased;
                    _ = decode_cancel.cancelled() => return Ok(()),
                    result = feed.queue_packet(&packet.bytes) => result?,
                }
            }
            if !decode_cancel.is_cancelled() {
                feed.complete_input()?;
                wait_for_time(&mut audio_progress, profile.range.end, &decode_cancel).await?;
            }
        }
        Ok::<_, anyhow::Error>(())
    };
    let playback = async {
        let result = tokio::try_join!(render, sound);
        if result.is_err() {
            decode_cancel.cancel();
        }
        done.cancel();
        result.map(|_| ())
    };
    let clock = async {
        let origin = tokio::select! {
            biased;
            _ = decode_cancel.cancelled() => return Ok(()),
            _ = done.cancelled() => return Ok(()),
            start = origin => start?,
        };
        let clock = sound_clock.map_or(PlaybackClock::Monotonic(origin), PlaybackClock::Device);
        let result = advance(
            profile,
            &control,
            clock,
            sample_frames,
            &sender,
            &done,
            &decode_cancel,
        )
        .await;
        if result.is_err() {
            decode_cancel.cancel();
        }
        result
    };
    let decode = async {
        let result = engine
            .decode_verified_program(input, profile, sink, decode_cancel.clone())
            .await;
        if result.is_err() {
            decode_cancel.cancel();
        }
        result
    };
    let (displayed, clocked, decoded) = tokio::join!(playback, clock, decode);
    let parsed = pipe.settled().await;
    let released = match device {
        Some(device) => device.settle().await,
        None => Ok(()),
    };
    displayed
        .and(clocked)
        .and(decoded.map_err(Into::into))
        .and(parsed.map(|_| ()).map_err(Into::into))
        .and(released)
}

async fn advance(
    profile: NativePreviewProfile,
    control: &nw_engine::NativePreviewControl,
    mut clock: PlaybackClock<'_>,
    sample_frames: u64,
    position: &watch::Sender<Rational>,
    done: &CancellationToken,
    cancel: &CancellationToken,
) -> Result<()> {
    let mut tick = tokio::time::interval(Duration::from_millis(20));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut last = profile.range.start;
    let mut progress = tokio::time::Instant::now();
    loop {
        tokio::select! {
            biased;
            _ = done.cancelled() => return Ok(()),
            _ = cancel.cancelled() => return Ok(()),
            _ = tick.tick() => {},
        }
        let at = match &mut clock {
            PlaybackClock::Monotonic(origin) => profile
                .range
                .start
                .checked_add(Rational::new(
                    origin.elapsed().as_nanos().min(i64::MAX as u128) as i64,
                    1_000_000_000,
                )?)?
                .min(profile.range.end),
            PlaybackClock::Device(clock) => {
                let played = clock.position()?;
                if played >= sample_frames {
                    // The audio device has played the last complete sample.
                    // Resolve the final fraction on the unchanged video clock.
                    profile.range.end
                } else {
                    profile
                        .range
                        .start
                        .checked_add(Rational::new(i64::try_from(played)?, PROGRAM_AUDIO_RATE)?)?
                }
            }
        };
        if last == at && at != profile.range.end {
            ensure!(
                progress.elapsed() < Duration::from_secs(2),
                "Native Program playback clock stopped"
            );
        } else {
            progress = tokio::time::Instant::now();
            control.advance(profile.generation, at)?;
            position.send_replace(at);
            last = at;
        }
    }
}
